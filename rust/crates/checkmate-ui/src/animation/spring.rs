//! Ressort amorti a masse unitaire, echantillonne sans fenetre.

use std::time::Duration;

/// Duree maximale d'un ressort, meme tres faiblement amorti.
pub const MAX_SETTLE: Duration = Duration::from_secs(5);

/// Tolerance de convergence, en fraction de la course.
const SETTLE_EPSILON: f32 = 0.001;

/// Ressort amorti lineaire, configure par sa raideur et son amortissement.
///
/// La position part de `0` et rejoint `1`. La reponse est analytique : elle
/// ne depend pas du pas de rafraichissement de la fenetre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    stiffness: f32,
    damping: f32,
}

impl Spring {
    /// Cree un ressort avec sa raideur et son amortissement.
    #[must_use]
    pub const fn new(stiffness: f32, damping: f32) -> Self {
        Self { stiffness, damping }
    }

    /// Raideur configuree.
    #[must_use]
    pub const fn stiffness(&self) -> f32 {
        self.stiffness
    }

    /// Amortissement configure.
    #[must_use]
    pub const fn damping(&self) -> f32 {
        self.damping
    }

    /// Reponse physique apres `elapsed`, bornee entre `0` et `1`.
    #[must_use]
    pub fn sample(&self, elapsed: Duration) -> f32 {
        self.sample_seconds(elapsed.as_secs_f32())
    }

    /// Progression bornee par `duration` : l'etat final est atteint a la fin.
    #[must_use]
    pub fn progress(&self, elapsed: Duration, duration: Duration) -> f32 {
        if duration.is_zero() || elapsed >= duration {
            return 1.0;
        }
        self.sample(elapsed)
    }

    /// Duree au bout de laquelle l'erreur restante est au plus 0,1 % de la
    /// course, bornee par [`MAX_SETTLE`] et au moins a une milliseconde.
    #[must_use]
    pub fn settle_duration(&self) -> Duration {
        let omega = self.stiffness.max(0.0).sqrt();
        if omega <= f32::EPSILON {
            return MAX_SETTLE;
        }
        let zeta = self.damping.max(0.0) / (2.0 * omega);
        let seconds = if zeta < 1.0 - 1e-4 {
            if zeta <= f32::EPSILON {
                MAX_SETTLE.as_secs_f32()
            } else {
                // |reste| <= exp(-zeta*omega*t) / sqrt(1 - zeta^2).
                let envelope = (1.0 - zeta * zeta).sqrt();
                (envelope / SETTLE_EPSILON).ln() / (zeta * omega)
            }
        } else if zeta <= 1.0 + 1e-4 {
            critical_settle_seconds(omega)
        } else {
            // |reste| <= (zeta / sqrt(zeta^2 - 1)) * exp(-omega*(zeta - s)*t).
            let root = (zeta * zeta - 1.0).sqrt();
            (zeta / root / SETTLE_EPSILON).ln() / (omega * (zeta - root))
        };
        Duration::from_secs_f32(seconds.clamp(0.001, MAX_SETTLE.as_secs_f32()))
    }

    fn sample_seconds(self, time: f32) -> f32 {
        if time <= 0.0 {
            return 0.0;
        }
        let stiffness = self.stiffness.max(0.0);
        if stiffness <= f32::EPSILON {
            return 1.0;
        }
        let omega = stiffness.sqrt();
        let zeta = self.damping.max(0.0) / (2.0 * omega);
        let displacement = if zeta < 1.0 - 1e-4 {
            let damped = omega * (1.0 - zeta * zeta).max(0.0).sqrt();
            let decay = (-zeta * omega * time).exp();
            let phase = damped * time;
            decay * (phase.cos() + (zeta * omega / damped) * phase.sin())
        } else if zeta <= 1.0 + 1e-4 {
            let decay = (-omega * time).exp();
            decay * (1.0 + omega * time)
        } else {
            let root = (zeta * zeta - 1.0).sqrt();
            let slow = -omega * (zeta - root);
            let fast = -omega * (zeta + root);
            (fast * (slow * time).exp() - slow * (fast * time).exp()) / (fast - slow)
        };
        if displacement.is_finite() {
            (1.0 - displacement).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }
}

impl Default for Spring {
    fn default() -> Self {
        Self::new(180.0, 22.0)
    }
}

/// Resout `(1 + omega*t) * exp(-omega*t) = SETTLE_EPSILON`.
///
/// `time` est exprime en unites `omega*t`; la decroissance critique n'est
/// monotone qu'a partir de zero, ce qui permet une dichotomie simple.
fn critical_settle_seconds(omega: f32) -> f32 {
    let max_seconds = MAX_SETTLE.as_secs_f32();
    let max_units = max_seconds * omega;
    let mut high = 1.0_f32;
    while critical_decay(high) > SETTLE_EPSILON && high < max_units {
        high = (high * 2.0).min(max_units);
    }
    if critical_decay(high) > SETTLE_EPSILON {
        return max_seconds;
    }
    let mut low = 0.0_f32;
    for _ in 0..32 {
        let middle = f32::midpoint(low, high);
        if critical_decay(middle) > SETTLE_EPSILON {
            low = middle;
        } else {
            high = middle;
        }
    }
    high / omega
}

fn critical_decay(units: f32) -> f32 {
    (1.0 + units) * (-units).exp()
}

#[cfg(test)]
mod tests {
    use super::{MAX_SETTLE, Spring};
    use std::time::Duration;

    #[test]
    fn le_ressort_part_de_zero_et_atteint_un() {
        let spring = Spring::default();
        assert_eq!(spring.sample(Duration::ZERO), 0.0);
        let duration = spring.settle_duration();
        assert_eq!(spring.progress(duration, duration), 1.0);
        assert!(spring.sample(duration) > 0.99);
    }

    #[test]
    fn les_valeurs_restent_bornees() {
        let spring = Spring::new(240.0, 18.0);
        for step in 0..=200 {
            let value = spring.sample(Duration::from_millis(step * 5));
            assert!(value.is_finite());
            assert!((0.0..=1.0).contains(&value), "valeur hors bornes : {value}");
        }
    }

    #[test]
    fn la_duree_de_retour_est_bornee() {
        for (stiffness, damping) in [
            (0.0, 0.0),
            (1.0, 0.0),
            (180.0, 22.0),
            (400.0, 80.0),
            (100.0, 2.0),
            (10_000.0, 1.0),
        ] {
            let duration = Spring::new(stiffness, damping).settle_duration();
            assert!(duration >= Duration::from_millis(1));
            assert!(duration <= MAX_SETTLE);
        }
    }

    #[test]
    fn la_duree_respecte_la_tolerance_annoncee() {
        for (stiffness, damping) in [(100.0, 20.0), (180.0, 22.0), (100.0, 60.0)] {
            let spring = Spring::new(stiffness, damping);
            let remaining = 1.0 - spring.sample(spring.settle_duration());
            assert!(
                remaining <= 0.001 + 1e-6,
                "erreur restante {remaining} pour ({stiffness}, {damping})"
            );
        }
    }

    #[test]
    fn une_raideur_nulle_rend_l_etat_final() {
        assert_eq!(Spring::new(0.0, 0.0).sample(Duration::from_millis(1)), 1.0);
    }

    #[test]
    fn une_duree_nulle_rend_l_etat_final() {
        let spring = Spring::default();
        assert_eq!(spring.progress(Duration::ZERO, Duration::ZERO), 1.0);
    }
}
