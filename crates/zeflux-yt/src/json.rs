//! Read-only JSON access for the InnerTube parsers.
//!
//! A response is 0.3-3 MB of JSON of which only a few hundred strings are kept. [`JsonDoc`] is a
//! flat list of nodes pointing back into the response body, so parsing allocates neither keys
//! nor strings. [`Json`] is implemented for it and for `&serde_json::Value`, which lets one
//! parser serve both response bodies and the public `&Value` entry points.

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::fmt;

/// Decision returned by a [`Json::walk`] visitor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Walk {
    /// Continue with the objects nested inside this one.
    Into,
    /// Skip everything nested inside this object.
    Over,
    /// End the whole walk.
    Stop,
}

/// Object keys that are looked up together.
pub(crate) struct Keys<const N: usize> {
    names: [&'static str; N],
    /// Union of `key_bit` over `names`.
    bits: u64,
}

impl<const N: usize> Keys<N> {
    pub(crate) const fn new(names: [&'static str; N]) -> Self {
        let mut bits = 0;
        let mut at = 0;
        while at < N {
            bits |= key_bit(names[at]);
            at += 1;
        }
        Self { names, bits }
    }
}

/// Signature bit of an object key. Objects store the union over their keys, so a clear bit
/// proves a key absent without looking at the members.
#[inline(always)]
const fn key_bit(key: &str) -> u64 {
    let bytes = key.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return 1;
    }
    let mix = len as u64
        | (bytes[0] as u64) << 8
        | (bytes[len / 2] as u64) << 16
        | (bytes[len - 1] as u64) << 24;
    1 << (mix.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58)
}

/// One JSON value with the lookup semantics of `serde_json::Value`.
pub(crate) trait Json<'a>: Copy {
    type Items: Iterator<Item = Self>;
    type Members: Iterator<Item = (&'a str, Self)>;

    fn as_str(self) -> Option<&'a str>;
    fn as_bool(self) -> Option<bool>;
    fn as_u64(self) -> Option<u64>;
    fn as_f64(self) -> Option<f64>;
    fn as_array(self) -> Option<Self::Items>;
    fn as_object(self) -> Option<Self::Members>;

    fn get(self, key: &str) -> Option<Self>;

    /// Looks up several members in one pass over the object.
    fn pick<const N: usize>(self, keys: &Keys<N>) -> [Option<Self>; N];

    /// Calls `visit` with the wanted members of every object that has any of them, in document
    /// order and parents before children. Returns `Walk::Stop` once a visitor asked to stop.
    fn walk<const N: usize>(
        self,
        keys: &Keys<N>,
        visit: &mut impl FnMut([Option<Self>; N]) -> Walk,
    ) -> Walk;

    /// `Value::pointer` for the escape-free literal paths used by the parsers.
    fn pointer(self, path: &str) -> Option<Self> {
        path.split('/').skip(1).try_fold(self, |node, token| {
            node.get(token)
                .or_else(|| node.as_array()?.nth(token.parse().ok()?))
        })
    }

    /// First `Some` that `find` returns in [`Json::walk`] order.
    fn find<const N: usize, T>(
        self,
        keys: &Keys<N>,
        mut find: impl FnMut([Option<Self>; N]) -> Option<T>,
    ) -> Option<T> {
        let mut found = None;
        self.walk(keys, &mut |members| {
            found = find(members);
            if found.is_some() {
                Walk::Stop
            } else {
                Walk::Into
            }
        });
        found
    }
}

pub(crate) struct ValueMembers<'a>(serde_json::map::Iter<'a>);

impl<'a> Iterator for ValueMembers<'a> {
    type Item = (&'a str, &'a Value);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(key, value)| (key.as_str(), value))
    }
}

impl<'a> Json<'a> for &'a Value {
    type Items = std::slice::Iter<'a, Value>;
    type Members = ValueMembers<'a>;

    fn as_str(self) -> Option<&'a str> {
        Value::as_str(self)
    }

    fn as_bool(self) -> Option<bool> {
        Value::as_bool(self)
    }

    fn as_u64(self) -> Option<u64> {
        Value::as_u64(self)
    }

    fn as_f64(self) -> Option<f64> {
        Value::as_f64(self)
    }

    fn as_array(self) -> Option<Self::Items> {
        Value::as_array(self).map(|items| items.iter())
    }

    fn as_object(self) -> Option<Self::Members> {
        Value::as_object(self).map(|map| ValueMembers(map.iter()))
    }

    fn get(self, key: &str) -> Option<Self> {
        // Comparing the few keys of an object directly beats hashing the wanted one.
        let mut members = Json::as_object(self)?;
        members
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }

    fn pick<const N: usize>(self, keys: &Keys<N>) -> [Option<Self>; N] {
        let mut found = [None; N];
        for (key, value) in Json::as_object(self).into_iter().flatten() {
            if let Some(slot) = keys.names.iter().position(|name| *name == key) {
                found[slot] = Some(value);
            }
        }
        found
    }

    fn walk<const N: usize>(
        self,
        keys: &Keys<N>,
        visit: &mut impl FnMut([Option<Self>; N]) -> Walk,
    ) -> Walk {
        let members = self.pick(keys);
        if members.iter().any(Option::is_some) {
            match visit(members) {
                Walk::Into => {}
                over_or_stop => return over_or_stop,
            }
        }
        let mut descend = |child: &'a Value| match child {
            Value::Object(_) | Value::Array(_) => child.walk(keys, visit) != Walk::Stop,
            _ => true,
        };
        let finished = match self {
            Value::Object(map) => map.values().all(&mut descend),
            Value::Array(items) => items.iter().all(&mut descend),
            _ => true,
        };
        if finished {
            Walk::Into
        } else {
            Walk::Stop
        }
    }
}

#[derive(Clone, Copy)]
enum Node {
    Null,
    Bool(bool),
    Unsigned(u64),
    Signed(i64),
    Float(f64),
    /// Text inside `JsonDoc::body`.
    Text {
        start: u32,
        len: u32,
    },
    /// Text inside `JsonDoc::unescaped`.
    Unescaped {
        start: u32,
        len: u32,
    },
    /// The next `len` nodes are the elements with their descendants.
    Array {
        len: u32,
    },
    /// The next `len` nodes are key, value, key, value... with the values' descendants.
    /// `keys` is the union of `key_bit` over the direct members' keys.
    Object {
        len: u32,
        keys: u64,
    },
}

impl Node {
    fn text<'t>(self, body: &'t str, unescaped: &'t str) -> Option<&'t str> {
        match self {
            Self::Text { start, len } => body.get(start as usize..(start + len) as usize),
            Self::Unescaped { start, len } => unescaped.get(start as usize..(start + len) as usize),
            _ => None,
        }
    }

    fn is_text(self, expected: &str, body: &str, unescaped: &str) -> bool {
        let (source, start, len) = match self {
            Self::Text { start, len } => (body, start as usize, len as usize),
            Self::Unescaped { start, len } => (unescaped, start as usize, len as usize),
            _ => return false,
        };
        len == expected.len() && &source.as_bytes()[start..start + len] == expected.as_bytes()
    }

    /// Number of nodes taken by this value, itself included.
    fn span(self) -> usize {
        match self {
            Self::Array { len } | Self::Object { len, .. } => len as usize + 1,
            _ => 1,
        }
    }
}

/// Parsed JSON document that owns its source text.
pub(crate) struct JsonDoc {
    body: String,
    /// Decoded copies of the strings that contained escapes.
    unescaped: String,
    nodes: Vec<Node>,
}

impl JsonDoc {
    /// Accepts and rejects exactly what `serde_json::from_slice::<Value>` does.
    pub(crate) fn parse(body: Vec<u8>) -> serde_json::Result<Self> {
        if u32::try_from(body.len()).is_err() {
            return Err(serde_json::Error::custom("JSON document exceeds 4 GiB"));
        }
        // Validating the body once is cheaper than validating every string in it.
        let body = match String::from_utf8(body) {
            Ok(body) => body,
            Err(invalid) => {
                return Err(serde_json::from_slice::<Value>(invalid.as_bytes())
                    .err()
                    .unwrap_or_else(|| serde_json::Error::custom(invalid)));
            }
        };
        let mut builder = Builder {
            body: &body,
            unescaped: String::new(),
            nodes: Vec::with_capacity(body.len() / 16),
        };
        let mut source = serde_json::Deserializer::from_str(&body);
        builder.deserialize(&mut source)?;
        source.end()?;
        let Builder {
            unescaped, nodes, ..
        } = builder;
        Ok(Self {
            body,
            unescaped,
            nodes,
        })
    }

    pub(crate) fn root(&self) -> JsonRef<'_> {
        JsonRef { doc: self, at: 0 }
    }

    fn text(&self, node: Node) -> Option<&str> {
        node.text(&self.body, &self.unescaped)
    }

    fn is_text(&self, at: usize, expected: &str) -> bool {
        self.nodes[at].is_text(expected, &self.body, &self.unescaped)
    }
}

struct Builder<'de> {
    body: &'de str,
    unescaped: String,
    nodes: Vec<Node>,
}

impl Builder<'_> {
    /// Value position of an earlier member of `object` with the same key as node `key`.
    fn earlier_member(&self, object: usize, key: usize) -> Option<usize> {
        let text = |node: Node| node.text(self.body, &self.unescaped);
        let mut at = object + 1;
        while at < key {
            if text(self.nodes[at]) == text(self.nodes[key]) {
                return Some(at + 1);
            }
            at += 1 + self.nodes[at + 1].span();
        }
        None
    }
}

impl<'de> DeserializeSeed<'de> for &mut Builder<'de> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for &mut Builder<'de> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any valid JSON value")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.nodes.push(Node::Null);
        Ok(())
    }

    fn visit_bool<E>(self, value: bool) -> Result<(), E> {
        self.nodes.push(Node::Bool(value));
        Ok(())
    }

    fn visit_u64<E>(self, value: u64) -> Result<(), E> {
        self.nodes.push(Node::Unsigned(value));
        Ok(())
    }

    fn visit_i64<E>(self, value: i64) -> Result<(), E> {
        self.nodes.push(Node::Signed(value));
        Ok(())
    }

    fn visit_f64<E>(self, value: f64) -> Result<(), E> {
        self.nodes.push(Node::Float(value));
        Ok(())
    }

    fn visit_borrowed_str<E>(self, text: &'de str) -> Result<(), E> {
        self.nodes.push(Node::Text {
            start: (text.as_ptr() as usize - self.body.as_ptr() as usize) as u32,
            len: text.len() as u32,
        });
        Ok(())
    }

    fn visit_str<E>(self, text: &str) -> Result<(), E> {
        self.nodes.push(Node::Unescaped {
            start: self.unescaped.len() as u32,
            len: text.len() as u32,
        });
        self.unescaped.push_str(text);
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        let at = self.nodes.len();
        self.nodes.push(Node::Null);
        while items.next_element_seed(&mut *self)?.is_some() {}
        self.nodes[at] = Node::Array {
            len: (self.nodes.len() - at - 1) as u32,
        };
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut members: A) -> Result<(), A::Error> {
        let at = self.nodes.len();
        self.nodes.push(Node::Null);
        let mut keys = 0;
        while let Some(bit) = members.next_key_seed(KeySeed(&mut *self))? {
            let key = self.nodes.len() - 1;
            let repeated = if keys & bit != 0 {
                self.earlier_member(at, key)
            } else {
                None
            };
            keys |= bit;
            members.next_value_seed(&mut *self)?;
            // Like `Value`, a repeated key keeps its first position and its last value.
            if let Some(old) = repeated {
                let value = self.nodes.split_off(key + 1);
                self.nodes.truncate(key);
                let old_end = old + self.nodes[old].span();
                self.nodes.splice(old..old_end, value);
            }
        }
        self.nodes[at] = Node::Object {
            len: (self.nodes.len() - at - 1) as u32,
            keys,
        };
        Ok(())
    }
}

/// Stores an object key and yields its `key_bit`.
struct KeySeed<'b, 'de>(&'b mut Builder<'de>);

impl<'de> DeserializeSeed<'de> for KeySeed<'_, 'de> {
    type Value = u64;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<u64, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl<'de> Visitor<'de> for KeySeed<'_, 'de> {
    type Value = u64;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string key")
    }

    fn visit_borrowed_str<E: Error>(self, key: &'de str) -> Result<u64, E> {
        self.0.visit_borrowed_str(key).map(|()| key_bit(key))
    }

    fn visit_str<E: Error>(self, key: &str) -> Result<u64, E> {
        self.0.visit_str(key).map(|()| key_bit(key))
    }
}

/// One value inside a [`JsonDoc`].
#[derive(Clone, Copy)]
pub(crate) struct JsonRef<'a> {
    doc: &'a JsonDoc,
    at: usize,
}

impl<'a> JsonRef<'a> {
    fn node(self) -> Node {
        self.doc.nodes[self.at]
    }

    fn end(self) -> usize {
        self.at + self.node().span()
    }

    /// Member values of an object; the key is the node in front of each.
    fn values(self) -> impl Iterator<Item = Self> {
        let end = self.end();
        let mut key = self.at + 1;
        std::iter::from_fn(move || {
            let value = Self {
                at: key + 1,
                ..self
            };
            (key < end).then(|| {
                key = value.end();
                value
            })
        })
    }
}

pub(crate) struct DocItems<'a> {
    next: JsonRef<'a>,
    end: usize,
}

impl<'a> Iterator for DocItems<'a> {
    type Item = JsonRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.next;
        if item.at >= self.end {
            return None;
        }
        self.next.at = item.end();
        Some(item)
    }
}

pub(crate) struct DocMembers<'a>(DocItems<'a>);

impl<'a> Iterator for DocMembers<'a> {
    type Item = (&'a str, JsonRef<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let key = self.0.next()?;
        let value = self.0.next()?;
        Some((key.as_str()?, value))
    }
}

impl<'a> Json<'a> for JsonRef<'a> {
    type Items = DocItems<'a>;
    type Members = DocMembers<'a>;

    fn as_str(self) -> Option<&'a str> {
        self.doc.text(self.node())
    }

    fn as_bool(self) -> Option<bool> {
        match self.node() {
            Node::Bool(value) => Some(value),
            _ => None,
        }
    }

    fn as_u64(self) -> Option<u64> {
        match self.node() {
            Node::Unsigned(value) => Some(value),
            Node::Signed(value) => u64::try_from(value).ok(),
            _ => None,
        }
    }

    fn as_f64(self) -> Option<f64> {
        match self.node() {
            Node::Unsigned(value) => Some(value as f64),
            Node::Signed(value) => Some(value as f64),
            Node::Float(value) => Some(value),
            _ => None,
        }
    }

    fn as_array(self) -> Option<Self::Items> {
        match self.node() {
            Node::Array { .. } => Some(DocItems {
                next: Self {
                    at: self.at + 1,
                    ..self
                },
                end: self.end(),
            }),
            _ => None,
        }
    }

    fn as_object(self) -> Option<Self::Members> {
        match self.node() {
            Node::Object { .. } => Some(DocMembers(DocItems {
                next: Self {
                    at: self.at + 1,
                    ..self
                },
                end: self.end(),
            })),
            _ => None,
        }
    }

    #[inline]
    fn get(self, key: &str) -> Option<Self> {
        let Node::Object { keys, .. } = self.node() else {
            return None;
        };
        if keys & key_bit(key) == 0 {
            return None;
        }
        self.values()
            .find(|value| self.doc.is_text(value.at - 1, key))
    }

    #[inline]
    fn pick<const N: usize>(self, wanted: &Keys<N>) -> [Option<Self>; N] {
        let mut found = [None; N];
        let Node::Object { keys, .. } = self.node() else {
            return found;
        };
        if keys & wanted.bits == 0 {
            return found;
        }
        for value in self.values() {
            let mut names = wanted.names.iter();
            if let Some(slot) = names.position(|name| self.doc.is_text(value.at - 1, name)) {
                found[slot] = Some(value);
            }
        }
        found
    }

    fn walk<const N: usize>(
        self,
        wanted: &Keys<N>,
        visit: &mut impl FnMut([Option<Self>; N]) -> Walk,
    ) -> Walk {
        let end = self.end();
        let mut at = self.at;
        while at < end {
            if let Node::Object { len, keys } = self.doc.nodes[at] {
                if keys & wanted.bits != 0 {
                    let members = Self { at, ..self }.pick(wanted);
                    if members.iter().any(Option::is_some) {
                        match visit(members) {
                            Walk::Into => {}
                            Walk::Over => at += len as usize,
                            Walk::Stop => return Walk::Stop,
                        }
                    }
                }
            }
            at += 1;
        }
        Walk::Into
    }
}
