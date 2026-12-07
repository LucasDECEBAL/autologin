//! Icone de zone de notification derivee du logo CheckMate.
//!
//! Le logo embarque (le meme PNG que le README) est decode une fois, reduit a
//! `ICON_SIZE` puis teinte selon l'etat. Les memes pixels servent au
//! StatusNotifierItem Linux et a l'icone Windows. Aucun fichier temporaire.

use std::sync::OnceLock;

/// Cote de l'icone, identique a `tray.status_image`.
pub const ICON_SIZE: u32 = 64;

/// Logo CheckMate, partage avec le README et les installeurs.
const LOGO_PNG: &[u8] = include_bytes!("../../../../watcher/assets/checkmate.png");

/// Couleur de la marque claire dans le logo.
const MARK: [f32; 3] = [247.0, 244.0, 238.0];

/// Canal minimal du fond du logo, base de la couverture de la marque.
const LOGO_BACKGROUND_MIN: f32 = 92.0;

/// Etat visuel de l'icone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayMode {
    /// Surveillance normale.
    #[default]
    Active,
    /// Hors creneau ou attention douce.
    Outside,
    /// Creneau deja signe.
    Signed,
    /// Absence detectee.
    Absent,
    /// Erreur de surveillance.
    Error,
    /// Mise a jour requise.
    Blocked,
    /// Mise a jour disponible.
    Updating,
    /// Signature en cours.
    Signing,
}

impl TrayMode {
    /// Convertit le `mode` de `/api/status`.
    #[must_use]
    pub fn from_status(mode: &str) -> Self {
        match mode {
            "outside" | "attention" => Self::Outside,
            "signed" | "paused" => Self::Signed,
            "absent" => Self::Absent,
            "error" => Self::Error,
            "blocked" => Self::Blocked,
            "updating" | "update" => Self::Updating,
            "signing" => Self::Signing,
            _ => Self::Active,
        }
    }

    fn color(self) -> [u8; 3] {
        match self {
            Self::Active => [47, 111, 79],
            Self::Outside | Self::Updating => [154, 107, 47],
            Self::Signed => [31, 27, 22],
            Self::Absent => [107, 114, 128],
            Self::Error | Self::Blocked => [179, 38, 30],
            Self::Signing => [108, 92, 231],
        }
    }

    /// Vrai si la zone de notification doit attirer l'attention.
    #[must_use]
    pub fn needs_attention(self) -> bool {
        matches!(self, Self::Error | Self::Blocked | Self::Updating)
    }
}

/// Logo decode, en RGBA non premultiplie.
struct Logo {
    pixels: Vec<[u8; 4]>,
    width: u32,
    height: u32,
}

fn decode_logo() -> Option<Logo> {
    let decoder = png::Decoder::new(LOGO_PNG);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buffer.truncate(info.buffer_size());
    Some(Logo {
        pixels: buffer
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
            .collect(),
        width: info.width,
        height: info.height,
    })
}

fn logo() -> Option<&'static Logo> {
    static LOGO: OnceLock<Option<Logo>> = OnceLock::new();
    LOGO.get_or_init(decode_logo).as_ref()
}

/// Icone RGBA, prete pour un `tray_icon::Icon` ou une conversion ARGB.
#[must_use]
pub fn rgba(mode: TrayMode) -> Vec<u8> {
    let color = mode.color();
    let logo = logo().expect("logo CheckMate embarque lisible");
    let mut pixels = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            pixels.extend_from_slice(&tinted(sample(logo, x, y), color));
        }
    }
    pixels
}

/// Icone ARGB32 en ordre reseau, format attendu par `ksni`.
#[must_use]
pub fn argb32(mode: TrayMode) -> Vec<u8> {
    let mut pixels = rgba(mode);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *pixel;
        *pixel = [alpha, red, green, blue];
    }
    pixels
}

/// Moyenne d'un bloc du logo pour une case de l'icone.
fn sample(logo: &Logo, x: u32, y: u32) -> [u8; 4] {
    let x0 = x * logo.width / ICON_SIZE;
    let x1 = ((x + 1) * logo.width / ICON_SIZE)
        .max(x0 + 1)
        .min(logo.width);
    let y0 = y * logo.height / ICON_SIZE;
    let y1 = ((y + 1) * logo.height / ICON_SIZE)
        .max(y0 + 1)
        .min(logo.height);
    let mut rgb = [0_u32; 3];
    let mut alpha = 0_u32;
    let mut colored = 0_u32;
    for source_y in y0..y1 {
        for source_x in x0..x1 {
            let pixel = logo.pixels[(source_y * logo.width + source_x) as usize];
            alpha += u32::from(pixel[3]);
            if pixel[3] == 0 {
                continue;
            }
            for index in 0..3 {
                rgb[index] += u32::from(pixel[index]);
            }
            colored += 1;
        }
    }
    let cases = (x1 - x0) * (y1 - y0);
    if cases == 0 || colored == 0 {
        return [0, 0, 0, 0];
    }
    [
        u8::try_from(rgb[0] / colored).unwrap_or(u8::MAX),
        u8::try_from(rgb[1] / colored).unwrap_or(u8::MAX),
        u8::try_from(rgb[2] / colored).unwrap_or(u8::MAX),
        u8::try_from(alpha / cases).unwrap_or(u8::MAX),
    ]
}

/// Remplace le fond du logo par la couleur d'etat et garde la marque claire.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn tinted(pixel: [u8; 4], color: [u8; 3]) -> [u8; 4] {
    let [red, green, blue, alpha] = pixel;
    if alpha == 0 {
        return [0, 0, 0, 0];
    }
    let lowest = f32::from(red.min(green).min(blue));
    let mark = ((lowest - LOGO_BACKGROUND_MIN) / (255.0 - LOGO_BACKGROUND_MIN)).clamp(0.0, 1.0);
    let mix = |base: u8, light: f32| (f32::from(base) * (1.0 - mark) + light * mark).round() as u8;
    [
        mix(color[0], MARK[0]),
        mix(color[1], MARK[1]),
        mix(color[2], MARK[2]),
        alpha,
    ]
}

#[cfg(test)]
mod tests {
    use super::{ICON_SIZE, TrayMode, argb32, logo, rgba, tinted};

    #[test]
    fn le_logo_embarque_est_lisible() {
        let logo = logo().expect("logo");
        assert!(logo.width >= ICON_SIZE && logo.height >= ICON_SIZE);
        assert_eq!(logo.pixels.len(), (logo.width * logo.height) as usize);
    }

    #[test]
    fn les_coins_sont_transparents() {
        let pixels = rgba(TrayMode::Active);
        assert_eq!(pixels.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        for (x, y) in [(0, 0), (ICON_SIZE - 1, 0), (0, ICON_SIZE - 1)] {
            let index = ((y * ICON_SIZE + x) * 4) as usize;
            assert_eq!(pixels[index + 3], 0);
        }
    }

    #[test]
    fn la_teinte_reprend_la_couleur_de_l_etat_et_la_marque() {
        assert_eq!(
            tinted([108, 92, 231, 255], [47, 111, 79]),
            [47, 111, 79, 255]
        );
        assert_eq!(
            tinted([255, 255, 255, 255], [47, 111, 79]),
            [247, 244, 238, 255]
        );
        assert_eq!(tinted([0, 0, 0, 0], [47, 111, 79]), [0, 0, 0, 0]);
    }

    #[test]
    fn l_icone_melange_le_fond_colore_et_la_marque_claire() {
        let pixels = rgba(TrayMode::Error);
        let mut fond = false;
        let mut marque = false;
        for pixel in pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[3] == 255)
        {
            fond |= pixel[..3] == [179, 38, 30];
            marque |= pixel[..3] == [247, 244, 238];
        }
        assert!(fond, "fond colore absent");
        assert!(marque, "marque claire absente");
    }

    #[test]
    fn argb_place_l_alpha_en_tete() {
        let source = rgba(TrayMode::Active);
        let index = source
            .as_chunks::<4>()
            .0
            .iter()
            .position(|pixel| *pixel == [47, 111, 79, 255])
            .expect("fond opaque");
        let pixels = argb32(TrayMode::Active);
        assert_eq!(&pixels[index * 4..index * 4 + 4], &[255, 47, 111, 79]);
    }

    #[test]
    fn les_modes_python_sont_reconnus() {
        assert_eq!(TrayMode::from_status("outside"), TrayMode::Outside);
        assert_eq!(TrayMode::from_status("signed"), TrayMode::Signed);
        assert_eq!(TrayMode::from_status("error"), TrayMode::Error);
        assert_eq!(TrayMode::from_status("signing"), TrayMode::Signing);
        assert_eq!(TrayMode::from_status("inconnu"), TrayMode::Active);
        assert!(TrayMode::Error.needs_attention());
        assert!(!TrayMode::Active.needs_attention());
    }
}
