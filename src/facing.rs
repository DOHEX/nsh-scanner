//! [`CameraFacing`]: which of the device's cameras a view scans with.

use nsh_core::prelude::*;

/// Which camera a [`ScannerView`](crate::ScannerView) scans with: the one
/// on the device's back, or the one on the side of its display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PropEnum)]
#[non_exhaustive]
pub enum CameraFacing {
    /// The camera on the back, facing away from the user.
    #[default]
    #[prop(rename = "back")]
    Back,
    /// The camera beside the display, facing the user. Its preview shows a
    /// mirror image, as a selfie camera's does; codes are read as they are,
    /// and placed where the mirror image shows them.
    #[prop(rename = "front")]
    Front,
}

impl CameraFacing {
    /// Its name (`"back"`, `"front"`), as TS has it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Back => "back",
            Self::Front => "front",
        }
    }

    /// The facing named `name` ([`Self::name`]).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "back" => Some(Self::Back),
            "front" => Some(Self::Front),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_facing_is_found_by_its_name() {
        for facing in [CameraFacing::Back, CameraFacing::Front] {
            assert_eq!(CameraFacing::from_name(facing.name()), Some(facing));
        }
        assert_eq!(CameraFacing::from_name("user"), None);
    }
}
