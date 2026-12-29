//! Real QR matrix encoding of the core PairingPayload JSON.

use qrcode::{Color, EcLevel, QrCode};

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
}
