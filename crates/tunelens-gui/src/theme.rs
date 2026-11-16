//! The palette: teal, amber and red for level and state, on quiet greys. Colour encodes
//! level and state only; everything else is grey or the text colour.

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
    pub hover: Hsla,
    pub signal: Hsla,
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
        Self {
            background: c(0x16181c),
            panel: c(0x1b1e23),
            raised: c(0x23272e),
            rule: c(0x2e333b),
            text: c(0xd7dae0),
            mute: c(0x8a8f98),
            select: c(0x2d4f67),
            hover: c(0x252a31),
            signal: c(0x4fb3a9),
            caution: c(0xe3b341),
            over: c(0xe5534b),
            track: c(0x2a2e35),
        }
    }

    /// The same roles, darkened where they sit on white so they keep their contrast.
    pub fn light() -> Self {
        Self {
            background: c(0xf4f5f7),
            panel: c(0xffffff),
            raised: c(0xeceef1),
            rule: c(0xdcdfe4),
            text: c(0x1f2328),
            mute: c(0x5f6672),
            select: c(0xcfe3ef),
            hover: c(0xe8ebef),
            signal: c(0x1f8379),
            caution: c(0x9a6700),
            over: c(0xc4342e),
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
