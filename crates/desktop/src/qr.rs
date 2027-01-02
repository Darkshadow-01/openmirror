//! Real QR matrix encoding of the core PairingPayload JSON.

use qrcode::{Color, EcLevel, QrCode};

/// QR Code spec quiet zone: four modules of light border on every side.
pub const QUIET_ZONE_MODULES: usize = 4;
pub const QR_EXPIRING_SOON_SECS: u64 = 15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QrLayout {
    pub tile_size: f32,
    pub module_size: f32,
    pub symbol_offset: f32,
    pub symbol_size: f32,
    pub quiet_zone: f32,
}

impl QrLayout {
    /// Fit the matrix plus a four-module quiet zone inside `tile_size`, snapping every
    /// module and edge to whole physical pixels so the QR stays sharp at any OS scale.
    pub fn fit(tile_size: f32, matrix_width: usize, pixels_per_point: f32) -> Self {
        let ppp = pixels_per_point.max(0.1);
        let total_modules = matrix_width + QUIET_ZONE_MODULES * 2;
        let card_px = (tile_size * ppp).floor().max(1.0);
        let module_px = (card_px / total_modules as f32).floor().max(1.0);
        let total_px = module_px * total_modules as f32;
        let free_px = (card_px - total_px).max(0.0);
        let side_px = (free_px / 2.0).floor();
        let module = module_px / ppp;
        let symbol_offset = (side_px + module_px * QUIET_ZONE_MODULES as f32) / ppp;
        Self {
            tile_size: card_px / ppp,
            module_size: module,
            symbol_offset,
            symbol_size: module_px * matrix_width as f32 / ppp,
            quiet_zone: module_px * QUIET_ZONE_MODULES as f32 / ppp,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QrExpiryState {
    Active {
        remaining_secs: u64,
        expiring_soon: bool,
    },
    Expired,
}

impl QrExpiryState {
    pub fn from(expires_at: u64, now_unix: u64) -> Self {
        let remaining_secs = expires_at.saturating_sub(now_unix);
        if remaining_secs == 0 {
            Self::Expired
        } else {
            Self::Active {
                remaining_secs,
                expiring_soon: remaining_secs <= QR_EXPIRING_SOON_SECS,
            }
        }
    }
}

pub fn format_qr_countdown(state: QrExpiryState) -> String {
    match state {
        QrExpiryState::Active { remaining_secs, .. } => {
            format!(
                "Refreshes in {}:{:02}",
                remaining_secs / 60,
                remaining_secs % 60
            )
        }
        QrExpiryState::Expired => "QR expired - tap Refresh".into(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    pub width: usize,
    dark: Vec<bool>,
}

impl QrMatrix {
    pub fn encode(text: &str) -> Result<Self, String> {
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L)
            .map_err(|e| e.to_string())?;
        let width = code.width();
        let dark = code
            .to_colors()
            .into_iter()
            .map(|color| color == Color::Dark)
            .collect();
        Ok(Self { width, dark })
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark.get(y * self.width + x).copied().unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_actual_payload_into_a_qr_matrix() {
        let a = QrMatrix::encode(r#"{"version":1,"port":47654}"#).unwrap();
        let b = QrMatrix::encode(r#"{"version":1,"port":47655}"#).unwrap();
        assert!(a.width >= 21);
        assert_eq!(a.dark.len(), a.width * a.width);
        assert!(a.dark.iter().any(|&dark| dark));
        assert!(a.dark.iter().any(|&dark| !dark));
        assert_ne!(a, b);
        assert!(!a.is_dark(a.width, a.width));
    }

    #[test]
    fn layout_keeps_a_four_module_quiet_zone_on_crisp_physical_pixels() {
        for tile in [232.0_f32, 170.5] {
            for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
                for matrix_width in [21usize, 53, 57] {
                    let layout = QrLayout::fit(tile, matrix_width, ppp);
                    assert!(layout.module_size >= 1.0);
                    assert!(
                        (layout.tile_size * ppp - (layout.tile_size * ppp).round()).abs() < 0.001
                    );
                    assert!(
                        (layout.module_size * ppp - (layout.module_size * ppp).round()).abs()
                            < 0.001
                    );
                    assert!(
                        (layout.symbol_offset * ppp - (layout.symbol_offset * ppp).round()).abs()
                            < 0.001
                    );
                    assert!(
                        (layout.quiet_zone - layout.module_size * QUIET_ZONE_MODULES as f32).abs()
                            < 0.001
                    );
                    assert!(layout.symbol_offset + 0.001 >= layout.quiet_zone);
                    assert!(
                        layout.symbol_offset + layout.symbol_size + layout.quiet_zone
                            <= layout.tile_size + 0.001
                    );
                    assert!(
                        (layout.symbol_size - layout.module_size * matrix_width as f32).abs()
                            < 0.001
                    );
                }
            }
        }
    }

    #[test]
    fn expiry_state_reports_countdown_urgency_and_expiry() {
        assert_eq!(
            QrExpiryState::from(1_000, 935),
            QrExpiryState::Active {
                remaining_secs: 65,
                expiring_soon: false
            }
        );
        assert_eq!(
            format_qr_countdown(QrExpiryState::from(1_000, 935)),
            "Refreshes in 1:05"
        );
        assert_eq!(
            QrExpiryState::from(1_000, 985),
            QrExpiryState::Active {
                remaining_secs: 15,
                expiring_soon: true
            }
        );
        assert_eq!(QrExpiryState::from(1_000, 1_000), QrExpiryState::Expired);
        assert_eq!(
            format_qr_countdown(QrExpiryState::from(1_000, 1_001)),
            "QR expired - tap Refresh"
        );
    }
}
