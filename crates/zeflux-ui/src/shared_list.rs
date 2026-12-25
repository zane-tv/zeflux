use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A `Vec<T>` whose clone is a refcount bump. Views, click handlers and the PiP and Dynamic Island
/// windows hold clones instead of deep copies; the first mutation after a clone detaches from it, so
/// no holder ever observes a half-applied change.
#[derive(Debug)]
pub struct SharedList<T>(Arc<Vec<T>>);

impl<T> Clone for SharedList<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for SharedList<T> {
    fn default() -> Self {
        Self(Arc::new(Vec::new()))
    }
}

impl<T> From<Vec<T>> for SharedList<T> {
    fn from(items: Vec<T>) -> Self {
        Self(Arc::new(items))
    }
}

impl<T> FromIterator<T> for SharedList<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self(Arc::new(items.into_iter().collect()))
    }
}

impl<'a, T> IntoIterator for &'a SharedList<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<T> Deref for SharedList<T> {
    type Target = Vec<T>;

    #[inline]
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T: Clone> DerefMut for SharedList<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Vec<T> {
        Arc::make_mut(&mut self.0)
    }
}

impl<T> SharedList<T> {
    /// Whether both handles still share one allocation. Any mutation detaches, so `true` means
    /// nothing derived from one of them can be stale for the other.
    #[inline]
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Handle to one element that stays valid however the list changes afterwards.
    #[inline]
    pub fn entry(&self, index: usize) -> Option<Entry<T>> {
        (index < self.0.len()).then(|| Entry { list: self.clone(), index })
    }
}

/// One element of a [`SharedList`], held by click handlers instead of a deep copy of the element.
#[derive(Debug)]
pub struct Entry<T> {
    list: SharedList<T>,
    index: usize,
}

impl<T> Clone for Entry<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self { list: self.list.clone(), index: self.index }
    }
}

impl<T> Deref for Entry<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.list[self.index]
    }
}

impl<T: Clone + PartialEq> SharedList<T> {
    /// Take over `items` only when they differ, so republishing an unchanged list never allocates.
    pub fn publish(&mut self, items: &[T]) {
        if self.0.as_slice() != items {
            self.0 = Arc::new(items.to_vec());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutation_detaches_from_published_clones() {
        let mut queue = SharedList::from(vec![1, 2, 3]);
        let published = queue.clone();
        queue.remove(0);
        queue.push(4);
        assert_eq!(*published, [1, 2, 3]);
        assert_eq!(*queue, [2, 3, 4]);
    }

    #[test]
    fn publish_keeps_the_allocation_of_an_unchanged_list() {
        let mut bridge = SharedList::from(vec!["a".to_string(), "b".to_string()]);
        let before = Arc::as_ptr(&bridge.0);
        bridge.publish(&["a".to_string(), "b".to_string()]);
        assert_eq!(Arc::as_ptr(&bridge.0), before);
        bridge.publish(&["a".to_string()]);
        assert_eq!(*bridge, ["a".to_string()]);
    }
}
