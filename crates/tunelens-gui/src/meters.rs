//! GPU-drawn instruments: the level meter and (later) the spectrum. Each paints with
//! `canvas` from `present`'s numbers; the colours follow `present::zone`.

use gpui::{Bounds, Hsla, Pixels, Window, canvas, fill, point, prelude::*, px};
use tunelens::present::{self, Scale};

use crate::theme::Theme;

fn x_at(bounds: &Bounds<Pixels>, fraction: f64) -> Pixels {
    bounds.origin.x + bounds.size.width * fraction as f32
}

fn bar(window: &mut Window, bounds: &Bounds<Pixels>, from: f64, to: f64, color: Hsla) {
    if to > from {
        window.paint_quad(fill(
            Bounds::from_corners(
                point(x_at(bounds, from), bounds.origin.y),
                point(x_at(bounds, to), bounds.bottom()),
            ),
            color,
        ));
    }
}

/// One meter: a track, filled to the level in each zone's colour (teal to -6 dBFS, amber to
/// 0, red past it), with a hairline at full scale that the fill can cross.
pub fn meter(scale: Scale, db: Option<f64>, theme: Theme) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            window.paint_quad(fill(bounds, theme.track));
            if let Some(db) = db {
                let level = scale.position(db);
                let caution = scale.position(-6.0);
                let zero = scale.position(0.0);
                bar(
                    window,
                    &bounds,
                    0.0,
                    level.min(caution),
                    theme.tone(present::zone(-7.0)),
                );
                bar(
                    window,
                    &bounds,
                    caution,
                    level.min(zero),
                    theme.tone(present::zone(-1.0)),
                );
                bar(window, &bounds, zero, level, theme.tone(present::zone(1.0)));
            }
            let zero = x_at(&bounds, scale.position(0.0));
            window.paint_quad(fill(
                Bounds::from_corners(
                    point(zero, bounds.origin.y - px(3.)),
                    point(zero + px(1.), bounds.bottom() + px(3.)),
                ),
                theme.mute,
            ));
        },
    )
    .h(px(12.))
    .w_full()
}

/// The third-octave spectrum: one column per band, rising to its level; bands past the
/// cutoff in the quiet rule colour, so a wall reads as a change, not as empty space.
pub fn spectrum(bands: Vec<(f64, bool)>, theme: Theme) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let slot = bounds.size.width / bands.len() as f32;
            let gap = (slot * 0.25).min(px(4.));
            for (i, &(height, beyond)) in bands.iter().enumerate() {
                let left = bounds.origin.x + slot * i as f32;
                let top = bounds.bottom() - bounds.size.height * height.max(0.01) as f32;
                window.paint_quad(fill(
                    Bounds::from_corners(
                        point(left, top),
                        point(left + slot - gap, bounds.bottom()),
                    ),
                    if beyond { theme.rule } else { theme.signal },
                ));
            }
        },
    )
    .size_full()
}
