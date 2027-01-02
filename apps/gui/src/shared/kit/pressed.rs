//! The buttons that pages get: those of `rune_kit`, which also shrink a little while pressed.
//! Their methods have the names and signatures of `rune_kit`, with what pages use of them.

use rune::{Color, El, Icon, IntoPressHandler};
use rune_kit::{ButtonSkin, ButtonVariant, ControlSize, IconButtonVariant};

use super::theme::{self, Kit};

macro_rules! pressed {
    ($name:ident, $variant:ty, $disabled:expr) => {
        pub(crate) struct $name {
            inner: rune_kit::$name,
            /// By which rune knows it again. Without one the keyboard stays at its place in the
            /// tree, whatever button comes to stand there.
            key: Option<String>,
            /// Nothing moves under the pointer while it answers an approval.
            answers: bool,
            disabled: bool,
            aria_disabled: bool,
            flush: bool,
            skin: Option<Box<dyn FnOnce(ButtonSkin) -> ButtonSkin>>,
        }

        impl $name {
            pub(super) fn of(inner: rune_kit::$name) -> Self {
                Self {
                    inner,
                    key: None,
                    answers: false,
                    disabled: false,
                    aria_disabled: false,
                    flush: false,
                    skin: None,
                }
            }

            pub(crate) fn variant(mut self, variant: $variant) -> Self {
                self.inner = self.inner.variant(variant);
                self
            }

            pub(crate) fn control_size(mut self, size: ControlSize) -> Self {
                self.inner = self.inner.control_size(size);
                self
            }

            pub(crate) fn aria_disabled(mut self, disabled: bool) -> Self {
                self.aria_disabled = disabled;
                self.inner = self.inner.aria_disabled(disabled);
                self
            }

            pub(crate) fn press_on_return(mut self, enabled: bool) -> Self {
                self.inner = self.inner.press_on_return(enabled);
                self
            }

            pub(crate) fn help(mut self, text: impl Into<String>) -> Self {
                self.inner = self.inner.help(text);
                self
            }

            pub(crate) fn skin_with(
                mut self,
                skin: impl FnOnce(ButtonSkin) -> ButtonSkin + 'static,
            ) -> Self {
                self.skin = Some(Box::new(skin));
                self
            }

            pub(crate) fn on_press<M>(mut self, handler: impl IntoPressHandler<M>) -> Self {
                self.inner = self.inner.on_press(handler);
                self
            }

            pub(crate) fn build(self, k: &Kit) -> El {
                let disabled = self.disabled || self.aria_disabled;
                let still = self.answers || disabled;
                let mut inner = self.inner;
                if let Some(skin) = self.skin {
                    let off = disabled.then(|| $disabled(k));
                    inner = inner.skin_with(move |rest| match off {
                        Some(off) => off(skin(rest)),
                        None => skin(rest),
                    });
                }
                let mut button = inner.build(k);
                if let Some(key) = self.key {
                    button = button.key(key);
                }
                if self.flush {
                    button = button.ml(-theme::BUTTON_PAD);
                }
                if still {
                    button
                } else {
                    button.press_scale(theme::pressed_scale(0.0, theme::BUTTON))
                }
            }
        }

        #[expect(
            dead_code,
            reason = "not all of them are used here, but branches that are not merged may"
        )]
        impl $name {
            pub(crate) fn disabled(mut self, disabled: bool) -> Self {
                self.disabled |= disabled;
                self.inner = self.inner.disabled(disabled);
                self
            }

            pub(crate) fn pressed(mut self, on: bool) -> Self {
                self.inner = self.inner.pressed(on);
                self
            }

            pub(crate) fn expanded(mut self, on: bool) -> Self {
                self.inner = self.inner.expanded(on);
                self
            }

            pub(crate) fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
                self.inner = self.inner.shortcut(shortcut);
                self
            }
        }
    };
}

/// A button with words that does nothing now: faint words, and a light edge in place of a ground.
/// It is as large as it will be.
fn faint(k: &Kit) -> impl FnOnce(ButtonSkin) -> ButtonSkin + use<> {
    let (ink, edge) = if k.is_increased_contrast() {
        (k.fg.subtle, k.stroke.contrast)
    } else {
        (k.fg.disabled, k.stroke.weak)
    };
    move |skin| {
        let edge = (skin.fill.a > 0.0 || skin.ring.is_some()).then_some((theme::HAIR, edge));
        skin.fill(Color::TRANSPARENT)
            .hover(Color::TRANSPARENT)
            .pressed(Color::TRANSPARENT)
            .ink(ink)
            .icon(ink)
            .ring(edge)
            .disabled_opacity(1.0)
    }
}

/// An icon fades as rune has it.
fn as_rune(_: &Kit) -> impl FnOnce(ButtonSkin) -> ButtonSkin + use<> {
    |skin| skin
}

pressed!(Button, ButtonVariant, faint);
pressed!(IconButton, IconButtonVariant, as_rune);

#[expect(dead_code, reason = "as above")]
impl Button {
    pub(crate) fn icon(mut self, icon: &'static Icon) -> Self {
        self.inner = self.inner.icon(icon);
        self
    }
}

impl Button {
    /// At the left edge of a column the words of a button without a ground stand on the edge, and
    /// the ground that comes under the pointer reaches out from there.
    pub(crate) fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    pub(super) fn answers(mut self) -> Self {
        self.answers = true;
        self
    }
}

impl IconButton {
    pub(crate) fn label(mut self, label: impl Into<String>) -> Self {
        self.inner = self.inner.label(label);
        self
    }
}

macro_rules! named {
    ($name:ident) => {
        impl $name {
            /// For one whose name says what it does, which is another button under another name.
            pub(super) fn named(mut self, name: &str) -> Self {
                self.key = Some(format!("press {name}"));
                self
            }
        }
    };
}

named!(Button);
named!(IconButton);
