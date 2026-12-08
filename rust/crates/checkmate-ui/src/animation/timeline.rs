//! Etapes nommees sur une meme ligne de temps.

use std::time::Duration;

use super::Easing;

#[derive(Debug, Clone)]
struct Step {
    name: &'static str,
    start: Duration,
    duration: Duration,
    easing: Easing,
}

/// Suite d'etapes nommees, chacune avec son debut, sa duree et son easing.
///
/// Une etape renvoie `0` avant son debut, une progression easée pendant son
/// execution et `1` apres sa fin. Plusieurs proprietes peuvent ainsi etre
/// pilotees par une seule animation GPUI.
#[derive(Debug, Clone)]
pub struct Timeline {
    steps: Vec<Step>,
    reduced: bool,
}

impl Timeline {
    /// Cree une ligne de temps, avec ou sans mouvement reduit.
    #[must_use]
    pub fn new(reduced: bool) -> Self {
        Self {
            steps: Vec::new(),
            reduced,
        }
    }

    /// Ajoute une etape nommee.
    #[must_use]
    pub fn with_step(
        mut self,
        name: &'static str,
        start: Duration,
        duration: Duration,
        easing: Easing,
    ) -> Self {
        self.steps.push(Step {
            name,
            start,
            duration,
            easing,
        });
        self
    }

    /// Vrai si le mouvement est reduit.
    #[must_use]
    pub const fn reduced(&self) -> bool {
        self.reduced
    }

    /// Duree totale, nulle en mouvement reduit.
    #[must_use]
    pub fn duration(&self) -> Duration {
        if self.reduced {
            return Duration::ZERO;
        }
        self.steps
            .iter()
            .map(|step| step.start + step.duration)
            .max()
            .unwrap_or_default()
    }

    /// Progression de l'etape `name` apres `elapsed`.
    ///
    /// Renvoie `None` si l'etape n'existe pas. En mouvement reduit, l'etat
    /// final `1` est renvoye directement.
    #[must_use]
    pub fn sample(&self, name: &str, elapsed: Duration) -> Option<f32> {
        let step = self.steps.iter().find(|step| step.name == name)?;
        if self.reduced {
            return Some(1.0);
        }
        if step.duration.is_zero() {
            return Some(if elapsed >= step.start { 1.0 } else { 0.0 });
        }
        if elapsed <= step.start {
            return Some(0.0);
        }
        let local = elapsed.saturating_sub(step.start);
        let fraction = (local.as_secs_f32() / step.duration.as_secs_f32()).clamp(0.0, 1.0);
        Some((step.easing)(fraction).clamp(0.0, 1.0))
    }

    /// Vrai si toutes les etapes sont terminees.
    #[must_use]
    pub fn is_finished(&self, elapsed: Duration) -> bool {
        elapsed >= self.duration()
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new(false)
    }
}

#[cfg(test)]
mod tests {
    use super::Timeline;
    use crate::animation::{ease_out_quint, linear};
    use std::time::Duration;

    fn timeline() -> Timeline {
        Timeline::new(false).with_step(
            "entree",
            Duration::from_millis(100),
            Duration::from_millis(200),
            linear,
        )
    }

    #[test]
    fn une_etape_respecte_son_debut_et_sa_fin() {
        let timeline = timeline();
        assert_eq!(timeline.sample("entree", Duration::ZERO), Some(0.0));
        assert_eq!(
            timeline.sample("entree", Duration::from_millis(100)),
            Some(0.0)
        );
        assert_eq!(
            timeline.sample("entree", Duration::from_millis(200)),
            Some(0.5)
        );
        assert_eq!(
            timeline.sample("entree", Duration::from_millis(300)),
            Some(1.0)
        );
        assert_eq!(
            timeline.sample("entree", Duration::from_secs(10)),
            Some(1.0)
        );
        assert_eq!(timeline.duration(), Duration::from_millis(300));
    }

    #[test]
    fn l_easing_de_l_etape_est_applique() {
        let timeline = Timeline::new(false).with_step(
            "entree",
            Duration::ZERO,
            Duration::from_millis(100),
            ease_out_quint,
        );
        let value = timeline
            .sample("entree", Duration::from_millis(50))
            .unwrap();
        assert!((value - 0.968_75).abs() < 1e-6, "valeur : {value}");
    }

    #[test]
    fn une_etape_de_duree_nulle_est_immediate() {
        let timeline = Timeline::new(false).with_step(
            "fin",
            Duration::from_millis(100),
            Duration::ZERO,
            linear,
        );
        assert_eq!(timeline.sample("fin", Duration::ZERO), Some(0.0));
        assert_eq!(
            timeline.sample("fin", Duration::from_millis(100)),
            Some(1.0)
        );
    }

    #[test]
    fn une_etape_inconnue_ne_rend_rien() {
        assert_eq!(timeline().sample("sortie", Duration::ZERO), None);
    }

    #[test]
    fn le_mouvement_reduit_affiche_l_etat_final() {
        let timeline = Timeline::new(true).with_step(
            "entree",
            Duration::from_millis(100),
            Duration::from_millis(200),
            linear,
        );
        assert_eq!(timeline.duration(), Duration::ZERO);
        assert_eq!(timeline.sample("entree", Duration::ZERO), Some(1.0));
        assert!(timeline.is_finished(Duration::ZERO));
    }

    #[test]
    fn une_ligne_vide_est_terminee() {
        let timeline = Timeline::default();
        assert_eq!(timeline.duration(), Duration::ZERO);
        assert!(timeline.is_finished(Duration::ZERO));
    }
}
