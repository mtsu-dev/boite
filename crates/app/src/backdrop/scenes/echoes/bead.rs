//! A bead of glass, drawn once.

use crate::backdrop::{
    Page,
    hue::{Rgb, linear, mix, paint, radial},
    pen::{Sheet, sheet},
    sums::count,
};

pub fn glass(page: &Page, ice: Rgb, frost: Rgb) -> Sheet {
    let Page { paper, ink, accent, dark, .. } = *page;
    let storm = if dark { paper } else { mix(ink, accent, 0.53) };
    sheet(192.0, 192.0, |pen| {
        pen.shift(96.0, 96.0);
        pen.circle(0.0, 0.0, 84.0);
        let stops = [
            (0.0, frost, 0.91),
            (0.27, accent, 0.92),
            (0.58, accent, 0.98),
            (0.82, storm, 0.87),
            (0.93, accent, 0.91),
            (1.0, frost, 0.97),
        ];
        pen.fill(&radial([7.0, 11.0, 0.0], [0.0, 0.0, 84.0], &stops));
        let stops = [(0.0, ice, 0.96), (0.32, frost, 0.65), (0.63, accent, 0.03), (0.84, ice, 0.06), (1.0, ice, 0.4)];
        pen.fill(&radial([-23.0, 33.0, 2.0], [0.0, 0.0, 86.0], &stops));
        pen.circle(0.0, 0.0, 81.0);
        pen.clip();
        pen.cloud(33.0, 61.0, [64.0, 28.0], ice, 0.93);
        for nth in count(6) {
            pen.begin();
            pen.oval([0.0, -32.0], [102.0, 69.0 + nth * 1.6], -0.36, 0.74, 2.4, false);
            pen.line(&paint(ice, 0.19 - nth * 0.024), 1.6);
        }
        pen.save_at(-27.0, -46.0, -0.53, 1.0, 0.52);
        pen.egg([0.0, 0.0], [54.0, 46.0], 0.0);
        pen.fill(&linear([0.0, -44.0], [0.0, 45.0], &[(0.0, ice, 0.93), (0.26, ice, 0.79), (1.0, ice, 0.02)]));
        pen.restore();
        pen.cloud(-43.0, -52.0, [21.0; 2], ice, 0.89);
        pen.disk(-49.0, -51.0, 6.0, ice, 0.97);
        pen.disk(55.0, -32.0, 4.0, ice, 0.91);
    })
}
