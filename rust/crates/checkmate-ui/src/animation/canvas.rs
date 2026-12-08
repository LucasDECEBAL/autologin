//! Progression par `Instant` et dessin progressif au canvas GPUI.

use std::time::{Duration, Instant};

use gpui::{Bounds, Pixels, Point, Rgba, Window, px};

/// Progression d'un dessin canvas depuis un `Instant`.
///
/// Le mouvement reduit et une duree nulle affichent directement l'etat final.
#[derive(Debug, Clone, Copy)]
pub struct Playback {
    start: Instant,
    duration: Duration,
    reduced: bool,
}

impl Playback {
    /// Demarre une progression maintenant.
    #[must_use]
    pub fn new(duration: Duration, reduced: bool) -> Self {
        Self::from_start(Instant::now(), duration, reduced)
    }

    /// Demarre une progression a un instant donne.
    #[must_use]
    pub fn from_start(start: Instant, duration: Duration, reduced: bool) -> Self {
        Self {
            start,
            duration,
            reduced,
        }
    }

    /// Temps ecoule depuis le debut.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// Progression normalisee entre `0` et `1`.
    #[must_use]
    pub fn progress(&self) -> f32 {
        super::progress(self.elapsed(), self.duration, self.reduced)
    }

    /// Vrai si l'etat final est atteint.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.reduced || self.elapsed() >= self.duration
    }

    /// Demande une nouvelle image tant que la progression n'est pas finie.
    pub fn request_frame(&self, window: &mut Window) {
        if !self.finished() {
            window.request_animation_frame();
        }
    }
}

/// Dessine le debut d'une ligne brisee, proportionnel a sa longueur.
pub fn paint_line(
    window: &mut Window,
    points: &[Point<Pixels>],
    progress: f32,
    width: Pixels,
    color: Rgba,
) {
    if points.len() < 2 || progress <= 0.0 {
        return;
    }
    let total: f32 = points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum();
    let mut remaining = total * progress.clamp(0.0, 1.0);
    let mut path = gpui::PathBuilder::stroke(width);
    path.move_to(points[0]);
    for pair in points.windows(2) {
        let length = distance(pair[0], pair[1]);
        if length <= f32::EPSILON {
            continue;
        }
        if remaining >= length {
            path.line_to(pair[1]);
            remaining -= length;
            continue;
        }
        let ratio = remaining / length;
        path.line_to(gpui::point(
            px(f32::from(pair[0].x) + (f32::from(pair[1].x) - f32::from(pair[0].x)) * ratio),
            px(f32::from(pair[0].y) + (f32::from(pair[1].y) - f32::from(pair[0].y)) * ratio),
        ));
        break;
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Dessine un cercle qui se trace dans le sens horaire.
pub fn paint_circle(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    progress: f32,
    width: Pixels,
    color: Rgba,
) {
    let box_width = f32::from(bounds.size.width);
    let box_height = f32::from(bounds.size.height);
    let center_x = f32::from(bounds.origin.x) + box_width / 2.0;
    let center_y = f32::from(bounds.origin.y) + box_height / 2.0;
    let radius = box_width.min(box_height) * 0.36;
    let sweep = std::f32::consts::TAU * progress.clamp(0.0, 1.0);
    let mut path = gpui::PathBuilder::stroke(width);
    for index in 0..=96_u8 {
        let fraction = f32::from(index) / 96.0;
        if fraction > progress {
            break;
        }
        let angle = -std::f32::consts::FRAC_PI_2 + sweep * fraction;
        let position = gpui::point(
            px(center_x + radius * angle.cos()),
            px(center_y + radius * angle.sin()),
        );
        if index == 0 {
            path.move_to(position);
        } else {
            path.line_to(position);
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Dessine une coche qui se trace depuis le debut.
pub fn paint_check(
    window: &mut Window,
    center: Point<Pixels>,
    span: f32,
    progress: f32,
    width: Pixels,
    color: Rgba,
) {
    let points = [
        gpui::point(center.x - px(span * 0.19), center.y + px(span * 0.01)),
        gpui::point(center.x - px(span * 0.05), center.y + px(span * 0.15)),
        gpui::point(center.x + px(span * 0.21), center.y - px(span * 0.14)),
    ];
    paint_line(window, &points, progress, width, color);
}

/// Dessine une croix dont les deux branches se tracent l'une apres l'autre.
pub fn paint_cross(
    window: &mut Window,
    center: Point<Pixels>,
    span: f32,
    progress: f32,
    width: Pixels,
    color: Rgba,
) {
    let offset = span * 0.14;
    let first = [
        gpui::point(center.x - px(offset), center.y - px(offset)),
        gpui::point(center.x + px(offset), center.y + px(offset)),
    ];
    let second = [
        gpui::point(center.x + px(offset), center.y - px(offset)),
        gpui::point(center.x - px(offset), center.y + px(offset)),
    ];
    paint_line(window, &first, (progress * 2.0).min(1.0), width, color);
    paint_line(
        window,
        &second,
        (progress * 2.0 - 1.0).clamp(0.0, 1.0),
        width,
        color,
    );
}

fn distance(from: Point<Pixels>, to: Point<Pixels>) -> f32 {
    let dx = f32::from(to.x) - f32::from(from.x);
    let dy = f32::from(to.y) - f32::from(from.y);
    dx.hypot(dy)
}

#[cfg(test)]
mod tests {
    use super::Playback;
    use std::time::{Duration, Instant};

    #[test]
    fn une_progression_terminee_affiche_l_etat_final() {
        let start = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("instant valide");
        let playback = Playback::from_start(start, Duration::from_millis(200), false);
        assert_eq!(playback.progress(), 1.0);
        assert!(playback.finished());
    }

    #[test]
    fn le_mouvement_reduit_affiche_l_etat_final() {
        let playback = Playback::from_start(Instant::now(), Duration::from_secs(5), true);
        assert_eq!(playback.progress(), 1.0);
        assert!(playback.finished());
    }

    #[test]
    fn une_duree_nulle_affiche_l_etat_final() {
        let playback = Playback::from_start(Instant::now(), Duration::ZERO, false);
        assert_eq!(playback.progress(), 1.0);
        assert!(playback.finished());
    }

    #[test]
    fn une_progression_en_cours_reste_bornee() {
        let start = Instant::now()
            .checked_sub(Duration::from_millis(50))
            .expect("instant valide");
        let playback = Playback::from_start(start, Duration::from_secs(1), false);
        let progress = playback.progress();
        assert!((0.0..1.0).contains(&progress), "progression : {progress}");
        assert!(!playback.finished());
    }
}
