use crate::state::{SettingsTab, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, img, point, prelude::*, px, rgba, BoxShadow, Context, FontWeight, MouseButton,
    ObjectFit, SharedString,
};
use zeflux_core::{BrowserKind, BrowserProfile, ZefluxPalette};
use zeflux_gpu::paint_glass_panel_rim;

/// Quiet Avatar Pill + Gear (`⌘,`) Settings trigger anchored at the bottom of the Editorial Rail.
pub fn render_rail_account_row(
    shell: &ZefluxAppShell,
    collapsed: bool,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let pal = *palette;
    let active_acct = shell.active_account.as_ref();
    let avatar_img = active_acct.and_then(|a| shell.thumbnail_avatar(a.avatar_url.as_deref()));
    let display = active_acct
        .map(|a| clean_clamp(&a.display_name, 16))
        .unwrap_or_else(|| s.sign_in.to_string());
    let tooltip_acct = active_acct
        .map(|a| a.display_name.clone())
        .unwrap_or_else(|| s.sign_in.to_string());
    let initial = active_acct
        .and_then(|a| a.display_name.chars().next())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "○".to_string());

    div()
        .h(px(46.0))
        .px(px(10.0))
        .border_t_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        // Quiet Avatar / Account Switcher Pill
        .child(
            div()
                .id("rail-account-pill")
                .flex_1()
                .min_w_0()
                .h(px(32.0))
                .px(if collapsed { px(0.0) } else { px(8.0) })
                .rounded_full()
                .flex()
                .flex_row()
                .items_center()
                .when(collapsed, |d| {
                    d.justify_center().tooltip(move |_, cx| {
                        zeflux_tooltip(tooltip_acct.clone(), None, pal, cx)
                    })
                })
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|st| st.bg(palette.plate))
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.toggle_account_popover(cx);
                }))
                .child(
                    div()
                        .w(px(22.0))
                        .h(px(22.0))
                        .flex_none()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(palette.plate)
                        .border_1()
                        .border_color(if shell.incognito_mode {
                            palette.text_primary
                        } else {
                            palette.border_hairline
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if let Some(image) = avatar_img {
                            img(image)
                                .size_full()
                                .rounded_full()
                                .object_fit(ObjectFit::Cover)
                                .into_any_element()
                        } else {
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_secondary)
                                .child(initial)
                                .into_any_element()
                        }),
                )
                .when(!collapsed, |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if active_acct.is_some() {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .child(display),
                    )
                    .when(shell.incognito_mode, |r| {
                        r.child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .flex_none()
                                .rounded_full()
                                .bg(palette.text_primary),
                        )
                    })
                }),
        )
        // Settings Gear Button (`⌘,`)
        .when(!collapsed, |row| {
            row.child(
                div()
                    .id("rail-settings-btn")
                    .w(px(30.0))
                    .h(px(30.0))
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(13.5))
                    .text_color(palette.text_secondary)
                    .hover(|st| st.bg(palette.plate))
                    .tooltip(move |_, cx| zeflux_tooltip(s.settings, Some("⌘,"), pal, cx))
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.open_settings_modal(None, cx);
                    }))
                    .child("⚙"),
            )
        })
}

/// Floating Account Switcher Popover anchored cleanly above the Rail footer.
pub fn render_account_popover(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;

    div()
        .id("account-popover-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, _, cx| {
                shell.account_popover_open = false;
                cx.notify();
            }),
        )
        .child(
            div()
                .id("account-popover-card")
                .absolute()
                .left(px(14.0))
                .bottom(px(58.0))
                .w(px(268.0))
                .p(px(10.0))
                .rounded(px(18.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_strong)
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000044).into(),
                    offset: point(px(0.0), px(12.0)),
                    blur_radius: px(28.0),
                    spread_radius: px(0.0),
                }])
                .flex()
                .flex_col()
                .gap(px(6.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(glass_t > 0.01, |card| {
                    card.child(
                        div().absolute().inset_0().child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_glass_panel_rim(
                                        window,
                                        bounds,
                                        px(18.0),
                                        lighting_aura,
                                        glass_t,
                                        beat_pulse,
                                    );
                                },
                            )
                            .size_full(),
                        ),
                    )
                })
                // Stored accounts list
                .children(shell.accounts.iter().map(|acct| {
                    let is_active = shell
                        .active_account
                        .as_ref()
                        .is_some_and(|a| a.id == acct.id);
                    let avatar_img = shell.thumbnail_avatar(acct.avatar_url.as_deref());
                    let initial = acct
                        .display_name
                        .chars()
                        .next()
                        .unwrap_or('Z')
                        .to_uppercase()
                        .to_string();
                    let switch_id = acct.id.clone();

                    div()
                        .id(SharedString::from(format!("pop-acct-{}", acct.id)))
                        .h(px(40.0))
                        .px(px(10.0))
                        .rounded(px(12.0))
                        .bg(if is_active {
                            palette.panel
                        } else {
                            rgba(0x00000000).into()
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.switch_account(&switch_id, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .flex_none()
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(palette.plate)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(if let Some(image) = avatar_img {
                                            img(image)
                                                .size_full()
                                                .rounded_full()
                                                .object_fit(ObjectFit::Cover)
                                                .into_any_element()
                                        } else {
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(palette.text_primary)
                                                .child(initial)
                                                .into_any_element()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.5))
                                        .font_weight(if is_active {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(palette.text_primary)
                                        .child(clean_clamp(&acct.display_name, 20)),
                                ),
                        )
                        .when(is_active, |r| {
                            r.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(palette.text_muted)
                                    .child("✓"),
                            )
                        })
                }))
                // Incognito Toggle Row
                .child(
                    div()
                        .id("pop-incognito-toggle")
                        .h(px(34.0))
                        .px(px(10.0))
                        .rounded(px(10.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.toggle_incognito(cx);
                        }))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(palette.text_primary)
                                .child(s.incognito_mode),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded_full()
                                .bg(if shell.incognito_mode {
                                    palette.cta_fill
                                } else {
                                    palette.plate
                                })
                                .text_color(if shell.incognito_mode {
                                    palette.cta_text
                                } else {
                                    palette.text_muted
                                })
                                .text_size(px(10.5))
                                .child(if shell.incognito_mode { "On" } else { "Off" }),
                        ),
                )
                .child(div().w_full().h(px(1.0)).bg(palette.border_hairline))
                // 1-Click Refresh Active Session Cookies
                .when(shell.active_account.is_some() && !shell.incognito_mode, |card| {
                    let expired = shell.is_account_session_expired();
                    let busy = shell.sign_in_busy;
                    card.child(
                        div()
                            .id("pop-refresh-session")
                            .h(px(34.0))
                            .px(px(10.0))
                            .rounded(px(10.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.plate))
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.account_popover_open = false;
                                shell.refresh_active_account_session(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(if expired {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if expired {
                                        palette.spark_ember
                                    } else {
                                        palette.text_primary
                                    })
                                    .child(if busy {
                                        s.refreshing_session
                                    } else {
                                        s.refresh_session
                                    }),
                            )
                            .when(expired, |row| {
                                row.child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(palette.spark_ember),
                                )
                            }),
                    )
                })
                // Add Account / Sign In
                .child(
                    div()
                        .id("pop-add-account")
                        .h(px(34.0))
                        .px(px(10.0))
                        .rounded(px(10.0))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.open_sign_in_modal(cx);
                        }))
                        .child(if shell.accounts.is_empty() {
                            s.sign_in
                        } else {
                            s.add_account
                        }),
                )
                // Open Settings -> Accounts
                .child(
                    div()
                        .id("pop-open-settings")
                        .h(px(34.0))
                        .px(px(10.0))
                        .rounded(px(10.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.open_settings_modal(Some(SettingsTab::Accounts), cx);
                        }))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(palette.text_secondary)
                                .child(s.settings),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette.text_tertiary)
                                .child("⌘,"),
                        ),
                )
                // Sign Out active account
                .when_some(shell.active_account.as_ref().map(|a| a.id.clone()), |col, active_id| {
                    col.child(
                        div()
                            .id("pop-sign-out")
                            .h(px(34.0))
                            .px(px(10.0))
                            .rounded(px(10.0))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.plate))
                            .text_size(px(12.5))
                            .text_color(palette.text_muted)
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.sign_out_account(&active_id, cx);
                            }))
                            .child(s.sign_out),
                    )
                }),
        )
}

/// Return the platform-appropriate browser list for cookie import (#320).
/// Safari is strictly macOS-only; Windows & Linux place Firefox first because it never
/// locks its cookie DB while open.
fn platform_browsers() -> &'static [BrowserKind] {
    #[cfg(target_os = "macos")]
    {
        &[
            BrowserKind::Chrome,
            BrowserKind::Safari,
            BrowserKind::Firefox,
            BrowserKind::Brave,
            BrowserKind::Edge,
        ]
    }
    #[cfg(target_os = "windows")]
    {
        &[
            BrowserKind::Firefox,
            BrowserKind::Chrome,
            BrowserKind::Edge,
            BrowserKind::Brave,
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        &[
            BrowserKind::Firefox,
            BrowserKind::Chrome,
            BrowserKind::Brave,
            BrowserKind::Edge,
        ]
    }
}

/// Profiles of a browser that has several, to import the login from the right one.
fn render_browser_profiles(
    shell: &ZefluxAppShell,
    browser: BrowserKind,
    profiles: &[BrowserProfile],
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(palette.text_muted)
                .child(s.choose_browser_profile),
        )
        .child(
            div()
                .id("signin-profiles")
                // Three and a half rows: the cut one shows that the list scrolls.
                .max_h(px(156.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(profiles.iter().enumerate().map(|(i, profile)| {
                    let folder = profile.id.clone();
                    let initial = profile.name.chars().next().unwrap_or('Z');
                    div()
                        .id(("signin-profile", i))
                        .h(px(42.0))
                        .flex_none()
                        .px(px(10.0))
                        .rounded(px(12.0))
                        .bg(palette.canvas)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.sign_in_from_browser(browser, Some(folder.clone()), cx);
                        }))
                        .child(
                            div()
                                .w(px(24.0))
                                .h(px(24.0))
                                .flex_none()
                                .rounded_full()
                                .bg(palette.plate)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(initial.to_uppercase().to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if profile.signed_in {
                                            palette.text_primary
                                        } else {
                                            palette.text_secondary
                                        })
                                        .child(clean_clamp(&profile.name, 32)),
                                )
                                .when_some(profile.email.as_deref(), |col, email| {
                                    col.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(palette.text_muted)
                                            .child(clean_clamp(email, 38)),
                                    )
                                }),
                        )
                        .when(!profile.signed_in, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.0))
                                    .text_color(palette.text_tertiary)
                                    .child(s.browser_profile_signed_out),
                            )
                        })
                })),
        )
}

/// Hybrid Sign-In Modal supporting 1-Click Browser Session Import, Paste Cookie / cURL,
/// Netscape cookies.txt, and OAuth Device Code.
pub fn render_sign_in_modal(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let anim = shell.modal_spring.value.clamp(0.0, 1.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;

    div()
        .id("signin-modal-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .bg(if shell.atmosphere_t > 0.5 {
            rgba(0x0000008c)
        } else {
            rgba(0x0b0a0948)
        })
        .opacity(anim)
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, window, cx| {
                shell.dismiss_modals(window, cx);
            }),
        )
        .child(
            div()
                .id("signin-modal-card")
                .relative()
                .w(px(520.0))
                .mt(px(-10.0 * (1.0 - anim)))
                .p(px(22.0))
                .rounded(px(22.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_strong)
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000050).into(),
                    offset: point(px(0.0), px(18.0)),
                    blur_radius: px(42.0),
                    spread_radius: px(0.0),
                }])
                .flex()
                .flex_col()
                .gap(px(12.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(glass_t > 0.01, |card| {
                    card.child(
                        div().absolute().inset_0().child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_glass_panel_rim(
                                        window,
                                        bounds,
                                        px(22.0),
                                        lighting_aura,
                                        glass_t,
                                        beat_pulse,
                                    );
                                },
                            )
                            .size_full(),
                        ),
                    )
                })
                // Header
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(20.0))
                                .font_weight(FontWeight::LIGHT)
                                .text_color(palette.text_primary)
                                .child(s.sign_in),
                        )
                        .child(
                            div()
                                .id("signin-close-btn")
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded_full()
                                .bg(palette.plate)
                                .text_size(px(13.0))
                                .text_color(palette.text_secondary)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .tooltip({
                                    let pal = *palette;
                                    move |_, cx| zeflux_tooltip(s.tt_close, Some("Esc"), pal, cx)
                                })
                                .on_click(cx.listener(|shell, _, window, cx| {
                                    shell.dismiss_modals(window, cx);
                                }))
                                .child("×"),
                        ),
                )
                // Method 1: 1-Click Browser Session Import
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(16.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(s.browser_session),
                                )
                                // The list of profiles takes the room of the hint: with both, the
                                // dialog would outgrow the smallest window.
                                .when(shell.browser_profiles.is_none(), |col| {
                                    col.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(palette.text_muted)
                                            .child(s.browser_session_hint),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(8.0))
                                .children(platform_browsers().iter().map(|&browser| {
                                    let picked = matches!(&shell.browser_profiles, Some((b, _)) if *b == browser);
                                    div()
                                        .id(SharedString::from(format!(
                                            "signin-browser-{}",
                                            browser.label()
                                        )))
                                        .h(px(32.0))
                                        .px(px(14.0))
                                        .rounded_full()
                                        .bg(if picked { palette.cta_fill } else { palette.canvas })
                                        .border_1()
                                        .border_color(palette.border_strong)
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if picked {
                                            palette.cta_text
                                        } else {
                                            palette.text_primary
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .when(!picked, |chip| chip.hover(|st| st.bg(palette.plate)))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.pick_browser(browser, cx);
                                        }))
                                        .child(browser.label())
                                })),
                        )
                        .when_some(shell.browser_profiles.as_ref(), |card, (browser, profiles)| {
                            card.child(render_browser_profiles(shell, *browser, profiles, palette, cx))
                        })
                        .when(cfg!(target_os = "windows"), |card| {
                            card.child(
                                div()
                                    .text_size(px(11.0))
                                    .line_height(px(15.5))
                                    .text_color(palette.text_tertiary)
                                    .child(s.windows_browser_tip),
                            )
                        }),
                )
                // Method 2: 1-Click Paste Cookie / cURL from Clipboard (#320)
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(16.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(s.paste_cookie_curl),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(palette.text_muted)
                                        .child(s.paste_cookie_curl_hint),
                                ),
                        )
                        .child(
                            div()
                                .id("signin-paste-clipboard-btn")
                                .h(px(32.0))
                                .px(px(14.0))
                                .flex_none()
                                .rounded_full()
                                .bg(palette.cta_fill)
                                .text_color(palette.cta_text)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.sign_in_from_clipboard(cx);
                                }))
                                .child(s.paste_from_clipboard),
                        ),
                )
                // Method 3: Netscape cookies.txt file picker
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(16.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(s.cookies_file),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(palette.text_muted)
                                        .child(s.cookies_file_hint),
                                ),
                        )
                        .child(
                            div()
                                .id("signin-cookies-file-btn")
                                .h(px(32.0))
                                .px(px(14.0))
                                .rounded_full()
                                .border_1()
                                .border_color(palette.border_strong)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.sign_in_from_cookies_dialog(cx);
                                }))
                                .child(s.import_cookies_file),
                        ),
                )
                // Method 3: OAuth Device Code
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(16.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(palette.text_primary)
                                                .child(s.device_code),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(palette.text_muted)
                                                .child(s.device_code_hint),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("signin-device-code-btn")
                                        .h(px(32.0))
                                        .px(px(14.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(palette.border_strong)
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(palette.plate))
                                        .on_click(cx.listener(|shell, _, _, cx| {
                                            shell.start_device_code_sign_in(cx);
                                        }))
                                        .child(s.start_device_code),
                                ),
                        )
                        .when_some(shell.device_code_session.clone(), |col, sess| {
                            col.child(
                                div()
                                    .p(px(12.0))
                                    .rounded(px(12.0))
                                    .bg(palette.canvas)
                                    .border_1()
                                    .border_color(palette.border_strong)
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(24.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_primary)
                                            .child(sess.user_code),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(palette.text_muted)
                                            .child(sess.verification_url),
                                    )
                                    .when_some(shell.device_code_status.clone(), |d, status| {
                                        d.child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(palette.text_tertiary)
                                                .child(status),
                                        )
                                    }),
                            )
                        }),
                )
                // Busy / Error feedback
                .when(shell.sign_in_busy, |col| {
                    col.child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(palette.panel)
                            .border_1()
                            .border_color(palette.border_hairline)
                            .text_size(px(12.0))
                            .text_color(palette.text_secondary)
                            .child(s.signing_in),
                    )
                })
                .when_some(shell.sign_in_error.clone(), |col, err| {
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .p(px(12.0))
                            .rounded(px(12.0))
                            .bg(palette.plate)
                            .border_1()
                            .border_color(palette.border_strong)
                            .text_size(px(12.0))
                            .line_height(px(17.5))
                            .text_color(palette.text_primary)
                            .child(crate::text::sanitize_ui_text(&err)),
                    )
                }),
        )
}
