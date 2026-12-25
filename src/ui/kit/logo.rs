//! Encore's logo, an opening quotation mark: in one colour, and with its own two.

use std::sync::OnceLock;

use egui::{Color32, Painter, Rect, Vec2};

use super::icons::Drawing;
use crate::ui::panel_theme::PanelTheme;

/// Units along the side of the logo's box.
const GRID: f32 = 512.0;

/// The outlines of the logo in one colour, in the form for small sizes: what is lit on the left of
/// the mark, and on the right.
const ONE_COLOUR: &str = "\
    M298.2 47.5L296.6 36.8L292 27L283.4 17.8L274 12.6L265.2 10.5L256.2 10.5L221.6 18.5\
    L200.1 25.9L184.4 32.9L167.3 42.6L154.2 51.9L143.1 61.5L130.7 74.7L121.4 87.1L112.1 102.8\
    L102.3 125.8L95.3 151.1L91.2 178.7L89.8 208.8L89.9 383.8L91.9 392.7L96 400.9L102 407.8\
    L109.4 413L119.7 416.7L131.9 417.4L132.8 226.7L135.5 204.1L139.9 182.9L146.2 163.2\
    L154.3 145L164.2 128.3L176 113.2L189.7 99.6L205.3 87.6L226.6 75.1L247.5 66.1L269.5 59\
    L298.2 52.8Z\
    M386.9 501.7L399.3 498.9L410 492.1L417.8 482.1L421.8 470L422.2 289L418.7 274.9L413.8 267.2\
    L408.6 262.1L395.8 255.2L380.1 253.6L380 424.2L377.2 436.6L369.2 448.7L358.8 456\
    L346.5 459.4L174.1 459.6L174.2 466.4L176.9 478.8L183.8 489.5L193.8 497.4L205.9 501.4Z\
    M336.4 211.2L347.1 198.3L366.4 187.1L373.1 181.1L379.8 170.4L382.4 160L382.4 128.2\
    L378.2 114.4L373.1 107L366.3 101.1L358.3 96.9L349.6 94.8L340.4 94.9L340 119.6L337.6 128.2\
    L334.2 134.6L325.7 143.8L308.6 153.4L298.2 163L290.4 177.4L286.5 195.4L285.8 211.4Z";

/// The outlines of the logo in two colours: its light from the left and from the right, and the mark
/// between them, which hides the edges of both.
const LEFT: &str = "\
    M315.2 46.1L310 36.2L303.6 29.4L294.2 23.6L283.4 20.7L274.1 20.8L256.5 24.3L237.7 29.2\
    L220.8 34.9L205.1 41.5L190.6 49L177.2 57.4L162 69.2L150.4 80.4L140.8 91.7L132.4 103.9\
    L123.2 120.5L115.4 139.6L110.5 155.9L106 177.7L103.3 201L102.5 225.3L102.5 402L103.6 411.3\
    L107.9 421.7L115.1 430.4L124.5 436.7L129.7 438.7L128.1 427.6L128.1 250.8L129 225.8\
    L131.6 203.3L136.1 181.5L142.4 161.3L148.8 146.1L160.7 125.3L176 106L191.4 91.5L212.5 76.7\
    L236.7 64.4L263.2 54.8L282.1 49.9L297.8 46.7L307.1 46.1L315.8 47.7Z";
const RIGHT: &str = "\
    M373 491.5L380.5 490.4L387.6 487.8L394 484L398.3 480.3L403.1 474.5L406.6 467.8L408.4 462.5\
    L409.5 455L409.1 268.4L406.6 259.4L400.8 249.7L392.5 242.1L382.3 237.3L383.9 248.4\
    L383.9 429.4L382.8 436.9L380.2 444L376.4 450.4L372.7 454.7L366.9 459.5L362 462.2\
    L354.9 464.8L347.4 465.9L166.4 465.9L155.3 464.3L160.1 474.5L167.7 482.8L177.3 488.6\
    L188.3 491.3Z\
    M314.6 209.5L318.7 196.3L325.6 185L334.6 176.7L350.4 168L357.6 162.2L364.2 153.2\
    L367.9 142.7L368.6 135.3L368.5 108.2L367.9 102.6L365.7 95.5L361.2 87.4L356.2 81.8\
    L348.7 76.4L341.3 73.3L342.9 82.6L342.9 111.6L341.9 119L339.4 126L335.6 132.4L329.3 139.2\
    L323.2 143.3L310.3 150.2L300.4 159L293.4 170.2L289 183.9L287.3 195.3L286.7 210.1\
    L314.5 210.1Z";
const MARK: &str = "\
    M287.5 209.3L288.1 195.6L289.8 183.7L292.7 173.8L296.8 165.4L301.6 158.8L308.2 152.7\
    L313.9 148.8L325.1 143.1L332.6 137.1L339.2 128L342.6 119.1L343.7 111.6L343.8 84.4\
    L342.1 73.2L339.2 66.2L335.1 59.8L329.7 54.4L323.4 50.1L316.5 47.1L309 45.5L301.4 45.4\
    L293.9 46.6L275 50.8L257.2 55.9L240.7 61.9L225.4 68.8L202.3 82.3L182.5 98.4L166.6 115.9\
    L152.8 136.7L141.7 161L134 186.6L129.3 214.7L127.3 245L127.5 431.4L129.6 440.7L133.9 449.3\
    L140.2 456.6L148 462.1L156.9 465.5L166.4 466.7L347.5 466.6L358.8 464.4L367.3 460.1\
    L374.6 453.8L380.1 446L383.5 437.1L384.7 427.6L384.7 248.4L383.9 240.8L381.7 233.5\
    L377 225.2L371.8 219.4L364 213.9L355.1 210.5L345.6 209.3Z";

/// The colour of the light from the left in the dark look and in the light one, and of that from
/// the right.
const LIME: [Color32; 2] = [
    Color32::from_rgb(0xc6, 0xff, 0x3d),
    Color32::from_rgb(0x8f, 0xd4, 0x00),
];
const VIOLET: Color32 = Color32::from_rgb(0x8b, 0x5c, 0xff);

/// Width and height of the logo in two colours, in the middle of its box.
const SIZE: Vec2 = Vec2::new(307.0, 471.0);

fn mark(path: &str) -> Drawing {
    Drawing::new(path, GRID, true)
}

/// Paints the logo in `color` on the square `rect`, for small sizes.
pub fn paint_logo(painter: &Painter, rect: Rect, color: Color32) {
    static LOGO: OnceLock<Drawing> = OnceLock::new();
    let logo = LOGO.get_or_init(|| mark(ONE_COLOUR));
    logo.paint(painter, rect, color);
}

/// The size of the logo in two colours where it is `height` high.
pub fn colour_logo_size(height: f32) -> Vec2 {
    SIZE * (height / SIZE.y)
}

/// Paints the logo in its own two colours over `rect`, which has its proportions, with the mark
/// between them in the colour of headings.
pub fn paint_colour_logo(painter: &Painter, t: &PanelTheme, rect: Rect) {
    static LOGO: OnceLock<[Drawing; 3]> = OnceLock::new();
    let [left, right, middle] = LOGO.get_or_init(|| [LEFT, RIGHT, MARK].map(mark));
    let lime = LIME[0].lerp_to_gamma(LIME[1], t.light);
    let place = Rect::from_center_size(rect.center(), Vec2::splat(rect.height() * GRID / SIZE.y));
    let at = middle.middle(place, painter.pixels_per_point());
    for (part, color, more) in [
        (left, lime, 0.5),
        (right, VIOLET, 0.5),
        (middle, t.heading, 0.0),
    ] {
        part.paint_around(painter, at, place.width(), color, more);
    }
}

#[cfg(test)]
mod tests {
    use egui::Pos2;

    use super::super::icons::tests::meshes;
    use super::*;

    fn bounds(pixels: f32, draw: impl FnMut(&Painter)) -> Rect {
        let drawn = meshes(pixels, draw);
        assert!(!drawn.is_empty());
        let bounds = drawn.iter().map(|mesh| mesh.calc_bounds());
        bounds.fold(Rect::NOTHING, Rect::union)
    }

    #[test]
    fn the_logo_is_all_there() {
        for (path, parts) in [(ONE_COLOUR, 3), (LEFT, 1), (RIGHT, 2), (MARK, 1)] {
            assert_eq!(mark(path).whole_shapes(), Some(parts));
        }
    }

    #[test]
    fn the_logo_keeps_its_proportions_in_its_box() {
        for pixels in [1.0, 1.33, 2.0] {
            // The soft edge.
            let edge = Vec2::splat(1.0 / pixels);
            for side in [26.0, 40.0, 100.0] {
                let place = Rect::from_min_size(Pos2::new(10.0, 10.3), Vec2::splat(side));
                let mark = bounds(pixels, |p| paint_logo(p, place, Color32::WHITE));
                // It can be moved by half a pixel.
                let room = place.expand(0.501 / pixels);
                assert!(room.contains_rect(mark), "{side} {mark:?}");
                let share = (mark.size() - edge) / side;
                let off = (share - Vec2::new(332.4, 491.2) / GRID).abs().max_elem();
                assert!(off < 0.002, "{side} at {pixels}: {share}");
                let off = (mark.center() - place.center()).abs().max_elem();
                assert!(off <= 0.51 / pixels + 0.002 * side, "{side} {off}");
            }
            for height in [26.0, 64.0, 128.0] {
                let size = colour_logo_size(height);
                assert!((size.x / size.y - 0.652).abs() < 0.001 && size.y == height);
                let place = Rect::from_min_size(Pos2::new(10.0, 10.3), size);
                let t = PanelTheme::default();
                let mark = bounds(pixels, |p| paint_colour_logo(p, &t, place));
                // Its outer parts are half a pixel larger.
                let off = (mark.size() - 2.0 * edge - size).abs().max_elem();
                assert!(off < 0.01 * height, "{height} at {pixels}: {mark:?}");
            }
        }
    }

    #[test]
    fn the_two_colours_are_those_of_the_look() {
        let colors = |light: bool| {
            let t = PanelTheme::new(None, light, Vec2::new(1920.0, 1080.0));
            let place = Rect::from_min_size(Pos2::ZERO, colour_logo_size(64.0));
            let drawn = meshes(1.0, |p| paint_colour_logo(p, &t, place));
            let colors = drawn.iter().map(|mesh| mesh.vertices[0].color);
            (colors.collect::<Vec<_>>(), t.heading)
        };
        let (dark, heading) = colors(false);
        assert_eq!(dark, [LIME[0], VIOLET, heading]);
        let (light, heading) = colors(true);
        assert_eq!(light, [LIME[1], VIOLET, heading]);
    }
}
