//! The palette: teal, amber and red for level and state, on quiet greys. Colour encodes
//! level and state only; everything else is grey or the text colour.
//!
//! Values follow the TuneLens UI standards: text 4.5:1 on every surface it sits on (hover and
//! selection included), control edges, the selection bar and the focus ring 3:1.

use gpui::{Hsla, WindowAppearance, rgb};
use tunelens::present::Tone;

#[derive(Clone, Copy)]
pub struct Theme {
    pub background: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub rule: Hsla,
    pub text: Hsla,
    pub mute: Hsla,
    pub select: Hsla,
    /// The bar beside the selected row: selection has a shape, not only a fill.
    pub select_edge: Hsla,
    pub hover: Hsla,
    /// The edge of buttons, the switch and the filter box.
    pub control_border: Hsla,
    /// Keyboard focus: the text colour, so it never borrows a level colour's meaning.
    pub focus_ring: Hsla,
    pub signal: Hsla,
    /// Text and marks on a `signal` fill.
    pub on_signal: Hsla,
    pub caution: Hsla,
    pub over: Hsla,
    /// The empty part of a meter's track.
    pub track: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl Theme {
    pub fn dark() -> Self {
        let (background, text) = (c(0x16181c), c(0xd7dae0));
        Self {
            background,
            panel: c(0x1b1e23),
            raised: c(0x23272e),
            rule: c(0x2e333b),
            text,
            mute: c(0x969ba3),
            select: c(0x203545),
            select_edge: c(0x5fa3d0),
            hover: c(0x252a31),
            control_border: c(0x667180),
            focus_ring: text,
            signal: c(0x4fb3a9),
            on_signal: background,
            caution: c(0xe3b341),
            over: c(0xf07f78),
            track: c(0x2a2e35),
        }
    }

    /// The same roles, darkened where they sit on white so they keep their contrast.
    pub fn light() -> Self {
        let (panel, text) = (c(0xffffff), c(0x1f2328));
        Self {
            background: c(0xf4f5f7),
            panel,
            raised: c(0xeceef1),
            rule: c(0xdcdfe4),
            text,
            mute: c(0x5f6672),
            select: c(0xe2eef6),
            select_edge: c(0x2f6f99),
            hover: c(0xe8ebef),
            control_border: c(0x808a97),
            focus_ring: text,
            signal: c(0x1c756c),
            on_signal: panel,
            caution: c(0x8f5f00),
            over: c(0xbb312b),
            track: c(0xe4e7eb),
        }
    }

    /// Follows the system's light or dark setting.
    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
        }
    }

    pub fn tone(&self, tone: Tone) -> Hsla {
        match tone {
            Tone::Normal => self.text,
            Tone::Mute => self.mute,
            Tone::Signal => self.signal,
            Tone::Caution => self.caution,
            Tone::Over => self.over,
        }
    }
}

/// The type scale, in rems against a 16px root, so a text-size setting scales it all.
pub mod text {
    use gpui::{Rems, rems};

    /// The selected file's name: 20px.
    pub fn headline() -> Rems {
        rems(1.25)
    }

    /// Everything else: 14px.
    pub fn body() -> Rems {
        rems(0.875)
    }

    /// Scale ticks, axis labels: 12px. Nothing is smaller.
    pub fn caption() -> Rems {
        rems(0.75)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Hsla) -> f32 {
        let rgba = c.to_rgb();
        let lin = |x: f32| {
            if x <= 0.039_28 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(rgba.r) + 0.7152 * lin(rgba.g) + 0.0722 * lin(rgba.b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_pair_meets_its_contrast_floor_in_both_themes() {
        for (name, t) in [("dark", Theme::dark()), ("light", Theme::light())] {
            let surfaces = [
                ("background", t.background),
                ("panel", t.panel),
                ("raised", t.raised),
                ("select", t.select),
                ("hover", t.hover),
            ];
            for (fg_name, fg) in [
                ("text", t.text),
                ("mute", t.mute),
                ("signal", t.signal),
                ("caution", t.caution),
                ("over", t.over),
            ] {
                for (bg_name, bg) in surfaces {
                    let ratio = contrast(fg, bg);
                    assert!(ratio >= 4.5, "{name}: {fg_name} on {bg_name} is {ratio:.2}");
                }
            }
            // Edges against the grounds a control sits on.
            for (edge_name, edge) in [
                ("control_border", t.control_border),
                ("focus_ring", t.focus_ring),
            ] {
                for (bg_name, bg) in &surfaces[..3] {
                    let ratio = contrast(edge, *bg);
                    assert!(
                        ratio >= 3.0,
                        "{name}: {edge_name} vs {bg_name} is {ratio:.2}"
                    );
                }
            }
            let edge = contrast(t.select_edge, t.panel);
            assert!(edge >= 3.0, "{name}: select_edge vs panel is {edge:.2}");
            let label = contrast(t.on_signal, t.signal);
            assert!(label >= 4.5, "{name}: on_signal on signal is {label:.2}");
            for (fill_name, fill) in [
                ("signal", t.signal),
                ("caution", t.caution),
                ("over", t.over),
            ] {
                let ratio = contrast(fill, t.track);
                assert!(ratio >= 3.0, "{name}: {fill_name} vs track is {ratio:.2}");
            }
        }
    }
}
