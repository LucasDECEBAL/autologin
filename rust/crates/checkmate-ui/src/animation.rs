//! Primitives d'animation partagees par les vues.
//!
//! GPUI ne fournit qu'un curseur `0 -> 1` et quelques easings. Ce module
//! centralise les calculs qui reviennent dans chaque animation : ressort
//! amorti, etapes nommees, interpolation et dessin progressif au canvas.
//!
//! `spring`, `timeline` et `interpolate` sont purs : aucun acces a une
//! fenetre, donc testables sans contexte GPUI. Seuls les helpers `canvas`
//! peignent et demandent des images.

pub mod canvas;
pub mod interpolate;
pub mod spring;
pub mod timeline;

use std::time::Duration;

use gpui::Animation;

pub use canvas::Playback;
pub use interpolate::Point;
pub use spring::Spring;
pub use timeline::Timeline;

/// Fonction d'easing : transforme une progression `0 -> 1` en `0 -> 1`.
pub type Easing = fn(f32) -> f32;

/// Progression lineaire, bornee.
#[must_use]
pub fn linear(progress: f32) -> f32 {
    progress.clamp(0.0, 1.0)
}

/// Deceleration quintique, identique a `gpui::ease_out_quint`.
#[must_use]
pub fn ease_out_quint(progress: f32) -> f32 {
    let inverse = 1.0 - progress.clamp(0.0, 1.0);
    1.0 - inverse.powi(5)
}

/// Animation GPUI ponctuelle avec easing.
#[must_use]
pub fn tween(duration: Duration, easing: Easing) -> Animation {
    Animation::new(duration).with_easing(easing)
}

/// Animation GPUI repetee, sans easing.
#[must_use]
pub fn repeat(duration: Duration) -> Animation {
    Animation::new(duration).repeat()
}

/// Progression normalisee, ou `1.0` si le mouvement est reduit.
#[must_use]
pub fn progress(elapsed: Duration, duration: Duration, reduced: bool) -> f32 {
    if reduced || duration.is_zero() {
        return 1.0;
    }
    (elapsed.as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::{ease_out_quint, linear, progress};
    use std::time::Duration;

    #[test]
    fn la_progression_est_bornee() {
        let duration = Duration::from_millis(200);
        assert_eq!(progress(Duration::ZERO, duration, false), 0.0);
        assert_eq!(progress(Duration::from_millis(100), duration, false), 0.5);
        assert_eq!(progress(Duration::from_secs(1), duration, false), 1.0);
    }

    #[test]
    fn le_mouvement_reduit_retourne_l_etat_final() {
        let duration = Duration::from_millis(200);
        assert_eq!(progress(Duration::ZERO, duration, true), 1.0);
        assert_eq!(progress(Duration::ZERO, Duration::ZERO, false), 1.0);
    }

    #[test]
    fn l_easing_quintique_est_borne_et_finit_a_un() {
        assert_eq!(linear(-1.0), 0.0);
        assert_eq!(linear(2.0), 1.0);
        assert_eq!(ease_out_quint(0.0), 0.0);
        assert_eq!(ease_out_quint(1.0), 1.0);
        assert!((ease_out_quint(0.5) - 0.968_75).abs() < 1e-6);
        assert!((0.0..=1.0).contains(&ease_out_quint(-2.0)));
        assert!((0.0..=1.0).contains(&ease_out_quint(2.0)));
    }
}
