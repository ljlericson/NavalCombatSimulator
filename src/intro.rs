//! What is shown when the game opens: a black screen with the credits, and then
//! one logo after the other. Then the home screen comes out of the dark.

use std::time::Duration;

use egui::{Align2, Color32, CursorIcon, LayerId, Order, Painter, Rect, TextureHandle, pos2, vec2};
use image::RgbaImage;

use crate::home_ui::{read_picture, show_picture};
use crate::theme;

/// What each of them made, and who they are. The licences of the ship models ask
/// for this. Links are in the README.
const CREDITS: [(&str, &str); 11] = [
    ("USS Arleigh Burke", "Yi Tsung Lee"),
    (
        "Type 26, Type 054A, Seahawk and Poseidon",
        "Muhamad Mirza Arrafi",
    ),
    ("Hobart and Ticonderoga classes", "ammar_ssr"),
    ("Type 055 class", "andertan"),
    ("Columbia-class submarine", "Anonuser383583934"),
    ("Container ship", "RM02"),
    ("Fishing boats", "gogiart"),
    ("Missile", "Jeyhun1985"),
    (
        "Terrain",
        "Mapzen, Tilezen and Land Information New Zealand",
    ),
    ("Barlow font", "The Barlow Project Authors"),
    ("Chakra Petch font", "The Chakra Petch Project Authors"),
];
const LICENCES: &str = "Models: CC BY 4.0 (Type 055: CC BY-ND 4.0), from Sketchfab.  Fonts: SIL Open Font License.  Links are in the README.";
/// Shown after them, in this order, and for how many seconds.
const LOGOS: [(&str, f32); 2] = [
    ("assets/logos/linus_ericson_studios.png", 6.0),
    ("assets/logos/wgpu_logo.png", 5.0),
];

/// Seconds from the first black picture until the home screen begins to appear,
/// loading included.
const TOTAL: f32 = 20.0;
/// The credits get what the logos leave of it, but never less than this.
const LEAST: f32 = 6.0;
/// Seconds that each of them needs to appear, to vanish, and to stay black afterwards.
const APPEAR: f32 = 1.0;
const VANISH: f32 = 0.7;
const PAUSE: f32 = 0.3;
/// Seconds until the home screen has come out of the dark.
const REVEAL: f32 = 1.3;

/// Share of the screen that a logo may take up. Pictures without a transparent
/// background get all of it, or their edges would show.
const ROOM: f32 = 0.5;
/// How much a logo grows while it is shown.
const GROWTH: f32 = 0.04;
/// Something that takes long must not swallow what is shown.
const LONGEST_FRAME: f32 = 0.1;
/// Anything as dark as this can't be seen on black.
const DARK: u8 = 60;
const LIGHT: [u8; 3] = [250, 249, 245];
/// All colours of a light part are at least this strong, and an outline covers at
/// least this share of a logo.
const BRIGHT: u8 = 225;
const OUTLINE: f32 = 0.01;

struct Logo {
    picture: TextureHandle,
    room: f32,
    /// How long it is shown.
    seconds: f32,
}

pub struct Intro {
    /// Seconds since the credits began to appear. Stands still before `begin`.
    time: f32,
    has_begun: bool,
    /// Seconds that the screen was black before that.
    loading: f32,
    /// `None` until they are loaded.
    logos: Option<Vec<Logo>>,
    was_skipped: bool,
}

/// What there is to see on the black screen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Credits,
    /// By its place in the list.
    Logo(usize),
}

impl Intro {
    pub fn new() -> Self {
        Self {
            time: 0.0,
            has_begun: false,
            loading: 0.0,
            logos: None,
            was_skipped: false,
        }
    }

    /// Until this is called the screen is just black, because the game was loading
    /// for this long.
    pub fn begin(&mut self, loading: Duration) {
        self.has_begun = true;
        self.loading = loading.as_secs_f32();
    }

    pub fn has_begun(&self) -> bool {
        self.has_begun
    }

    fn logos_time(&self) -> f32 {
        self.logos.iter().flatten().map(|logo| logo.seconds).sum()
    }

    fn credits_time(&self) -> f32 {
        (TOTAL - self.loading - self.logos_time()).max(LEAST)
    }

    /// When the home screen starts to appear.
    fn end(&self) -> f32 {
        if self.was_skipped {
            0.0
        } else if self.logos.is_none() {
            f32::MAX
        } else {
            self.credits_time() + self.logos_time()
        }
    }

    /// Is there nothing to see yet but black, credits and logos?
    pub fn hides_everything(&self) -> bool {
        !self.has_begun || self.time < self.end()
    }

    pub fn is_over(&self) -> bool {
        self.has_begun && self.time >= self.end() + REVEAL
    }

    /// Go straight on to the home screen.
    pub fn skip(&mut self) {
        if self.hides_everything() {
            self.was_skipped = true;
            self.time = 0.0;
        }
    }

    pub fn update(&mut self, elapsed: Duration) {
        if self.has_begun && (self.logos.is_some() || self.was_skipped) {
            self.time += elapsed.as_secs_f32().min(LONGEST_FRAME);
        }
    }

    /// What is visible, how strong it is, and which share of its time is over.
    fn part(&self) -> Option<(Part, f32, f32)> {
        if !self.hides_everything() || self.logos.is_none() {
            return None;
        }
        let (mut part, mut t, mut length) = (Part::Credits, self.time, self.credits_time());
        for (index, logo) in self.logos.iter().flatten().enumerate() {
            if t < length {
                break;
            }
            t -= length;
            (part, length) = (Part::Logo(index), logo.seconds);
        }
        let strength = (t / APPEAR).min((length - PAUSE - t) / VANISH);
        Some((part, smooth(strength.clamp(0.0, 1.0)), t / length))
    }

    fn darkness(&self) -> f32 {
        if self.hides_everything() {
            return 1.0;
        }
        1.0 - smooth(((self.time - self.end()) / REVEAL).min(1.0))
    }

    /// Goes on top of everything else.
    pub fn show(&mut self, context: &egui::Context) {
        if self.has_begun && self.logos.is_none() {
            let logos = LOGOS.iter().filter_map(|&(path, seconds)| {
                Logo::load(context, path, seconds)
                    .inspect_err(|e| eprintln!("warning: no logo {path}: {e:#}"))
                    .ok()
            });
            self.logos = Some(logos.collect());
        }
        let screen = context.content_rect();
        let layer = LayerId::new(Order::Tooltip, egui::Id::unique("intro"));
        let painter = context.layer_painter(layer);
        let black = Color32::from_black_alpha((self.darkness() * 255.0) as u8);
        painter.rect_filled(screen, 0.0, black);
        if self.hides_everything() {
            context.set_cursor_icon(CursorIcon::None);
        }
        match self.part() {
            Some((Part::Credits, strength, _)) => show_credits(&painter, screen, strength),
            Some((Part::Logo(index), strength, share)) => {
                if let Some(logo) = self.logos.iter().flatten().nth(index) {
                    logo.show(&painter, screen, strength, share);
                }
            }
            None => {}
        }
    }
}

impl Logo {
    fn load(context: &egui::Context, path: &str, seconds: f32) -> anyhow::Result<Self> {
        let mut picture = read_picture(path)?;
        let is_cut_out = picture.get_pixel(0, 0).0[3] == 0;
        if is_cut_out {
            lighten(&mut picture);
        }
        Ok(Self {
            picture: show_picture(context, path, &picture),
            room: if is_cut_out { ROOM } else { 1.0 },
            seconds,
        })
    }

    fn show(&self, painter: &Painter, screen: Rect, strength: f32, share: f32) {
        let size = self.picture.resolution_vec2();
        let scale = (screen.size() * self.room / size).min_elem();
        let grown = 1.0 + GROWTH * share;
        let place = Rect::from_center_size(screen.center(), size * scale * grown);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let tint = Color32::WHITE.gamma_multiply(strength);
        painter.image(self.picture.id(), place, whole, tint);
    }
}

/// Logos that were made for white paper have black letters. Make those light,
/// unless the logo has light parts, such as an outline: then it was made to be
/// seen on black as well.
fn lighten(picture: &mut RgbaImage) {
    let solid = |least: u8| {
        let pixels = picture.pixels().filter(|pixel| pixel.0[3] > 200);
        pixels
            .filter(|p| p.0[..3].iter().all(|c| *c >= least))
            .count()
    };
    if solid(BRIGHT) as f32 > solid(0) as f32 * OUTLINE {
        return;
    }
    for pixel in picture.pixels_mut() {
        let [r, g, b, alpha] = pixel.0;
        if r.max(g).max(b) < DARK {
            let [r, g, b] = LIGHT;
            pixel.0 = [r, g, b, alpha];
        }
    }
}

/// Two columns that meet in the middle: what it is, and who made it.
fn show_credits(painter: &Painter, screen: Rect, strength: f32) {
    // Laid out for a window of this many points, and as large as fits.
    let scale = (screen.size() / vec2(1100.0, 620.0)).min_elem().min(1.6);
    let row = 34.0 * scale;
    let gap = 16.0 * scale;
    let paint = |x: f32, y: f32, align: Align2, text: &str, font, color: Color32| {
        let place = pos2(screen.center().x + x, y);
        painter.text(place, align, text, font, color.gamma_multiply(strength));
    };
    let height = 80.0 * scale + row * CREDITS.len() as f32 + 60.0 * scale;
    let mut y = screen.center().y - height * 0.5;
    let title = theme::display(26.0 * scale);
    paint(0.0, y, Align2::CENTER_TOP, "CREDITS", title, theme::ACCENT);
    y += 80.0 * scale;
    for (work, creator) in CREDITS {
        let font = egui::FontId::proportional(18.0 * scale);
        let (left, right) = (Align2::RIGHT_TOP, Align2::LEFT_TOP);
        paint(-gap, y, left, work, font.clone(), theme::DIM);
        paint(gap, y, right, creator, font, Color32::WHITE);
        y += row;
    }
    y += 32.0 * scale;
    let small = egui::FontId::proportional(13.0 * scale);
    paint(0.0, y, Align2::CENTER_TOP, LICENCES, small, theme::DIM);
}

/// Begins and ends slowly.
fn smooth(share: f32) -> f32 {
    share * share * (3.0 - 2.0 * share)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(50);

    fn begun(loading: Duration) -> Intro {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut intro = Intro::new();
        // Black for as long as the game is loading.
        intro.update(Duration::from_secs(9));
        assert!(intro.hides_everything() && intro.part().is_none());
        intro.begin(loading);
        let input = egui::RawInput {
            max_texture_side: Some(8192),
            ..Default::default()
        };
        let mut output = context.run_pass(input, |context| intro.show(context));
        output.textures_delta.clear(); // nobody draws them
        intro
    }

    #[test]
    fn credits_and_both_logos_take_twenty_seconds() {
        for loading in [0.0, 2.5] {
            let mut intro = begun(Duration::from_secs_f32(loading));
            let mut seen = Vec::new();
            let mut time = loading;
            while intro.hides_everything() {
                assert_eq!(intro.darkness(), 1.0);
                if let Some((part, strength, _)) = intro.part()
                    && strength == 1.0
                    && !seen.contains(&part)
                {
                    seen.push(part);
                }
                intro.update(FRAME);
                time += FRAME.as_secs_f32();
            }
            assert_eq!(seen, [Part::Credits, Part::Logo(0), Part::Logo(1)]);
            assert!((time - TOTAL).abs() < 0.11, "{time} seconds");
            assert!(!intro.is_over() && intro.part().is_none());
            (0..30).for_each(|_| intro.update(FRAME));
            assert!(intro.is_over() && intro.darkness() == 0.0);
        }
    }

    #[test]
    fn it_can_be_skipped_at_any_time() {
        let mut intro = Intro::new();
        intro.skip();
        assert!(intro.hides_everything(), "nothing is loaded yet");
        intro.begin(Duration::ZERO);
        assert!(!intro.hides_everything() && !intro.is_over());
        intro.update(FRAME);
        let darkness = intro.darkness();
        intro.skip(); // too late, and it doesn't start again
        assert_eq!(intro.darkness(), darkness);

        let mut intro = begun(Duration::ZERO);
        (0..100).for_each(|_| intro.update(FRAME));
        intro.skip();
        assert!(!intro.hides_everything() && intro.darkness() == 1.0);
    }

    #[test]
    fn everybody_who_made_a_model_is_named() {
        let mut models = 0;
        for model in std::fs::read_dir("assets/models").unwrap() {
            let path = model.unwrap().path().join("license.txt");
            let text = std::fs::read_to_string(&path).unwrap();
            let author = text.lines().find_map(|line| line.strip_prefix("* author:"));
            let author = author.unwrap().split(" (http").next().unwrap().trim();
            let is_named = CREDITS.iter().any(|(_, creator)| *creator == author);
            assert!(is_named, "{author} is missing: {}", path.display());
            models += 1;
        }
        assert!(models > 0);
    }

    #[test]
    fn black_letters_become_light() {
        let mut picture = RgbaImage::new(3, 1);
        picture.put_pixel(0, 0, image::Rgba([20, 20, 19, 255]));
        picture.put_pixel(1, 0, image::Rgba([217, 119, 87, 255]));
        lighten(&mut picture);
        assert_eq!(picture.get_pixel(0, 0).0, [250, 249, 245, 255]);
        assert_eq!(picture.get_pixel(1, 0).0, [217, 119, 87, 255]);
        assert_eq!(picture.get_pixel(2, 0).0[3], 0, "still transparent");

        // With a white outline they can be seen already.
        picture.put_pixel(0, 0, image::Rgba([20, 20, 19, 255]));
        picture.put_pixel(2, 0, image::Rgba([255, 255, 255, 255]));
        lighten(&mut picture);
        assert_eq!(picture.get_pixel(0, 0).0, [20, 20, 19, 255]);
    }
}
