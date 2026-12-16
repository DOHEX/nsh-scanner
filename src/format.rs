//! [`BarcodeFormat`]: the symbologies the decoder reads.

use nsh_core::prelude::*;

/// A barcode symbology, named as the web's `BarcodeDetector` names it
/// (`"qr_code"`, `"ean_13"`).
///
/// Every format is here whatever the crate's features, but a build reads
/// only those whose [feature](Self::feature) is on: `qr` (the default) for
/// QR codes, `linear` for the linear codes, `2d` for Aztec, Data Matrix and
/// PDF417.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PropEnum)]
#[non_exhaustive]
pub enum BarcodeFormat {
    /// Aztec, a square 2D code with a bull's-eye at its center.
    #[prop(rename = "aztec")]
    Aztec,
    /// Code 128, a dense linear code of the full ASCII set.
    #[prop(rename = "code_128")]
    Code128,
    /// Code 39, a linear code of digits, capitals and a few symbols.
    #[prop(rename = "code_39")]
    Code39,
    /// Code 93, a denser successor of Code 39.
    #[prop(rename = "code_93")]
    Code93,
    /// Codabar, a linear code of digits and a few symbols (libraries,
    /// blood banks).
    #[prop(rename = "codabar")]
    Codabar,
    /// Data Matrix, a square or rectangular 2D code.
    #[prop(rename = "data_matrix")]
    DataMatrix,
    /// EAN-13, the 13-digit retail code.
    #[prop(rename = "ean_13")]
    Ean13,
    /// EAN-8, the 8-digit retail code of small packages.
    #[prop(rename = "ean_8")]
    Ean8,
    /// Interleaved 2 of 5, a linear code of digit pairs (cartons).
    #[prop(rename = "itf")]
    Itf,
    /// PDF417, a stacked linear code (boarding passes, ID cards).
    #[prop(rename = "pdf417")]
    Pdf417,
    /// QR code.
    #[default]
    #[prop(rename = "qr_code")]
    QrCode,
    /// UPC-A, the 12-digit retail code of North America.
    #[prop(rename = "upc_a")]
    UpcA,
    /// UPC-E, the zero-suppressed 8-digit UPC.
    #[prop(rename = "upc_e")]
    UpcE,
}

/// Each format with its name, as the `#[prop(rename)]`s above name it.
const NAMES: [(BarcodeFormat, &str); 13] = [
    (BarcodeFormat::Aztec, "aztec"),
    (BarcodeFormat::Code128, "code_128"),
    (BarcodeFormat::Code39, "code_39"),
    (BarcodeFormat::Code93, "code_93"),
    (BarcodeFormat::Codabar, "codabar"),
    (BarcodeFormat::DataMatrix, "data_matrix"),
    (BarcodeFormat::Ean13, "ean_13"),
    (BarcodeFormat::Ean8, "ean_8"),
    (BarcodeFormat::Itf, "itf"),
    (BarcodeFormat::Pdf417, "pdf417"),
    (BarcodeFormat::QrCode, "qr_code"),
    (BarcodeFormat::UpcA, "upc_a"),
    (BarcodeFormat::UpcE, "upc_e"),
];

impl BarcodeFormat {
    /// Its name (`"qr_code"`), as TS has it.
    pub fn name(self) -> &'static str {
        NAMES
            .iter()
            .find(|(format, _)| *format == self)
            .map(|(_, name)| *name)
            .expect("every format has a name")
    }

    /// The format named `name` ([`Self::name`]).
    pub fn from_name(name: &str) -> Option<Self> {
        NAMES
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(format, _)| *format)
    }

    /// The Cargo feature that builds its reader: `"qr"`, `"linear"` or
    /// `"2d"`.
    pub fn feature(self) -> &'static str {
        if self == Self::QrCode {
            "qr"
        } else if self.is_linear() {
            "linear"
        } else {
            "2d"
        }
    }

    /// Whether this build reads it: its [feature](Self::feature) is on. A
    /// format that is not is still a format, named and matched as any
    /// other, but asking for it reads nothing.
    pub fn is_enabled(self) -> bool {
        const QR: bool = cfg!(feature = "qr");
        const LINEAR: bool = cfg!(feature = "linear");
        const MATRIX: bool = cfg!(feature = "2d");
        if self == Self::QrCode {
            QR
        } else if self.is_linear() {
            LINEAR
        } else {
            MATRIX
        }
    }

    /// Whether it is a linear (1D) code: bars read along a line.
    pub fn is_linear(self) -> bool {
        matches!(
            self,
            Self::Code128
                | Self::Code39
                | Self::Code93
                | Self::Codabar
                | Self::Ean13
                | Self::Ean8
                | Self::Itf
                | Self::UpcA
                | Self::UpcE
        )
    }

    /// The format as rxing names it.
    pub(crate) fn to_rxing(self) -> rxing::BarcodeFormat {
        use rxing::BarcodeFormat as R;
        match self {
            Self::Aztec => R::AZTEC,
            Self::Code128 => R::CODE_128,
            Self::Code39 => R::CODE_39,
            Self::Code93 => R::CODE_93,
            Self::Codabar => R::CODABAR,
            Self::DataMatrix => R::DATA_MATRIX,
            Self::Ean13 => R::EAN_13,
            Self::Ean8 => R::EAN_8,
            Self::Itf => R::ITF,
            Self::Pdf417 => R::PDF_417,
            Self::QrCode => R::QR_CODE,
            Self::UpcA => R::UPC_A,
            Self::UpcE => R::UPC_E,
        }
    }

    /// The format of an rxing result; `None` for one this crate does not
    /// offer.
    pub(crate) fn from_rxing(format: &rxing::BarcodeFormat) -> Option<Self> {
        use rxing::BarcodeFormat as R;
        Some(match format {
            R::AZTEC => Self::Aztec,
            R::CODE_128 => Self::Code128,
            R::CODE_39 => Self::Code39,
            R::CODE_93 => Self::Code93,
            R::CODABAR => Self::Codabar,
            R::DATA_MATRIX => Self::DataMatrix,
            R::EAN_13 => Self::Ean13,
            R::EAN_8 => Self::Ean8,
            R::ITF => Self::Itf,
            R::PDF_417 => Self::Pdf417,
            R::QR_CODE => Self::QrCode,
            R::UPC_A => Self::UpcA,
            R::UPC_E => Self::UpcE,
            _ => return None,
        })
    }
}
