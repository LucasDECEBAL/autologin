//! Interpolation de scalaires, points et chemins.

use super::Easing;

/// Point 2D en coordonnees flottantes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    /// Cree un point.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Distance euclidienne a un autre point.
    #[must_use]
    pub fn distance_to(self, other: Self) -> f32 {
        let dx = other.x - self.x;
        let dy = other.y - self.y;
        dx.hypot(dy)
    }

    /// Interpole lineairement vers `other`, avec une progression bornee.
    #[must_use]
    pub fn lerp(self, other: Self, progress: f32) -> Self {
        Self::new(
            scalar(self.x, other.x, progress),
            scalar(self.y, other.y, progress),
        )
    }
}

/// Applique un easing et borne le resultat entre `0` et `1`.
#[must_use]
pub fn eased(progress: f32, easing: Easing) -> f32 {
    easing(progress.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

/// Interpole un scalaire.
#[must_use]
pub fn scalar(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress.clamp(0.0, 1.0)
}

/// Interpole un scalaire avec un easing.
#[must_use]
pub fn scalar_eased(from: f32, to: f32, progress: f32, easing: Easing) -> f32 {
    scalar(from, to, eased(progress, easing))
}

/// Interpole un point.
#[must_use]
pub fn point(from: Point, to: Point, progress: f32) -> Point {
    from.lerp(to, progress)
}

/// Interpole un point avec un easing.
#[must_use]
pub fn point_eased(from: Point, to: Point, progress: f32, easing: Easing) -> Point {
    from.lerp(to, eased(progress, easing))
}

/// Interpole deux listes de points de meme taille.
///
/// La plus courte des deux listes borne le resultat.
#[must_use]
pub fn points(from: &[Point], to: &[Point], progress: f32) -> Vec<Point> {
    from.iter()
        .zip(to)
        .map(|(from, to)| from.lerp(*to, progress))
        .collect()
}

/// Interpole deux listes de points avec un easing.
#[must_use]
pub fn points_eased(from: &[Point], to: &[Point], progress: f32, easing: Easing) -> Vec<Point> {
    points(from, to, eased(progress, easing))
}

/// Point situe a `progress` de la longueur totale d'un chemin.
///
/// Renvoie `None` pour un chemin vide.
#[must_use]
pub fn point_on_path(path: &[Point], progress: f32) -> Option<Point> {
    if path.is_empty() {
        return None;
    }
    if path.len() == 1 || progress <= 0.0 {
        return Some(path[0]);
    }
    if progress >= 1.0 {
        return Some(path[path.len() - 1]);
    }
    let total = path_length(path);
    if total <= f32::EPSILON {
        return Some(path[0]);
    }
    let mut remaining = total * progress;
    for pair in path.windows(2) {
        let length = pair[0].distance_to(pair[1]);
        if length <= f32::EPSILON {
            continue;
        }
        if remaining <= length {
            return Some(pair[0].lerp(pair[1], remaining / length));
        }
        remaining -= length;
    }
    Some(path[path.len() - 1])
}

/// Debut d'un chemin, tronque a `progress` de sa longueur.
#[must_use]
pub fn partial_path(path: &[Point], progress: f32) -> Vec<Point> {
    if path.is_empty() {
        return Vec::new();
    }
    if progress <= 0.0 {
        return vec![path[0]];
    }
    if progress >= 1.0 {
        return path.to_vec();
    }
    let total = path_length(path);
    if total <= f32::EPSILON {
        return vec![path[0]];
    }
    let mut remaining = total * progress;
    let mut result = vec![path[0]];
    for pair in path.windows(2) {
        let length = pair[0].distance_to(pair[1]);
        if length <= f32::EPSILON {
            continue;
        }
        if remaining >= length {
            result.push(pair[1]);
            remaining -= length;
            if remaining <= f32::EPSILON {
                break;
            }
            continue;
        }
        result.push(pair[0].lerp(pair[1], remaining / length));
        break;
    }
    result
}

fn path_length(path: &[Point]) -> f32 {
    path.windows(2)
        .map(|pair| pair[0].distance_to(pair[1]))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::{
        Point, eased, partial_path, point, point_eased, point_on_path, points, points_eased,
        scalar, scalar_eased,
    };
    use crate::animation::ease_out_quint;
    use std::f32::consts::SQRT_2;

    fn close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "attendu {expected}, obtenu {actual}"
        );
    }

    fn square() -> Vec<Point> {
        vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 10.0),
        ]
    }

    #[test]
    fn le_scalaire_est_borne() {
        close(scalar(10.0, 20.0, 0.0), 10.0);
        close(scalar(10.0, 20.0, 0.5), 15.0);
        close(scalar(10.0, 20.0, 1.0), 20.0);
        close(scalar(10.0, 20.0, -1.0), 10.0);
        close(scalar(10.0, 20.0, 2.0), 20.0);
    }

    #[test]
    fn le_scalaire_accepte_un_easing() {
        close(scalar_eased(0.0, 1.0, 0.5, ease_out_quint), 0.968_75);
        close(eased(-1.0, ease_out_quint), 0.0);
        close(eased(2.0, ease_out_quint), 1.0);
    }

    #[test]
    fn le_point_et_les_listes_sont_interpoles() {
        let from = Point::new(0.0, 0.0);
        let to = Point::new(10.0, 20.0);
        let middle = point(from, to, 0.5);
        close(middle.x, 5.0);
        close(middle.y, 10.0);
        let eased = point_eased(from, to, 0.5, ease_out_quint);
        close(eased.x, 9.687_5);

        let path = square();
        let shifted: Vec<Point> = path
            .iter()
            .map(|point| Point::new(point.x + 10.0, point.y + 5.0))
            .collect();
        let halfway = points(&path, &shifted, 0.5);
        assert_eq!(halfway.len(), path.len());
        close(halfway[1].x, 15.0);
        close(halfway[1].y, 2.5);
        assert_eq!(
            points_eased(&path, &shifted, 0.0, ease_out_quint).len(),
            path.len()
        );
        assert_eq!(points(&path, &shifted[..2], 0.5).len(), 2);
    }

    #[test]
    fn la_distance_utilise_pythagore() {
        close(
            Point::new(0.0, 0.0).distance_to(Point::new(1.0, 1.0)),
            SQRT_2,
        );
    }

    #[test]
    fn le_chemin_se_parcourt_par_longueur() {
        let path = square();
        close(point_on_path(&path, 0.25).unwrap().x, 5.0);
        close(point_on_path(&path, 0.25).unwrap().y, 0.0);
        close(point_on_path(&path, 0.5).unwrap().x, 10.0);
        close(point_on_path(&path, 0.5).unwrap().y, 0.0);
        close(point_on_path(&path, 0.75).unwrap().x, 10.0);
        close(point_on_path(&path, 0.75).unwrap().y, 5.0);
        assert_eq!(point_on_path(&path, 0.0), Some(Point::new(0.0, 0.0)));
        assert_eq!(point_on_path(&path, 1.0), Some(Point::new(10.0, 10.0)));
        assert_eq!(point_on_path(&[], 0.5), None);
        assert_eq!(
            point_on_path(&[Point::new(4.0, 2.0)], 0.5),
            Some(Point::new(4.0, 2.0))
        );
    }

    #[test]
    fn le_chemin_partiel_s_arrete_a_la_bonne_distance() {
        let path = square();
        assert_eq!(partial_path(&path, 0.0), vec![Point::new(0.0, 0.0)]);
        assert_eq!(
            partial_path(&path, 0.25),
            vec![Point::new(0.0, 0.0), Point::new(5.0, 0.0)]
        );
        assert_eq!(
            partial_path(&path, 0.5),
            vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0)]
        );
        assert_eq!(
            partial_path(&path, 0.75),
            vec![
                Point::new(0.0, 0.0),
                Point::new(10.0, 0.0),
                Point::new(10.0, 5.0)
            ]
        );
        assert_eq!(partial_path(&path, 1.0), path);
        assert_eq!(partial_path(&[], 0.5), Vec::new());
    }
}
