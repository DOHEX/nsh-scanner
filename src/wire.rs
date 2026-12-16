//! What crosses between a [`ScannerView`](crate::ScannerView)'s element and
//! its native component, as JSON: the props the element sends (`running`,
//! `paused`, `formats`, `scanArea`, `torch`, `zoom`, `facing`,
//! `tapToFocus`) and the events the component emits (`ready` with what the
//! camera can do, `scan` and `paused` with their codes, `error` with a code
//! and a message).

use nsh_core::JsonValue;
use serde_json::json;

use crate::{
    decode::DetectedBarcode,
    facing::CameraFacing,
    format::BarcodeFormat,
    geometry::{Point, Rect, Region},
};

/// `formats` as the element sends them: their names.
pub(crate) fn formats_json(formats: &[BarcodeFormat]) -> JsonValue {
    formats.iter().map(|format| format.name()).collect()
}

/// The formats the element sent; names of no format are left out.
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) fn formats_of(json: Option<&JsonValue>) -> Vec<BarcodeFormat> {
    json.and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter_map(|name| BarcodeFormat::from_name(name.as_str()?))
        .collect()
}

pub(crate) fn region_json(region: Region) -> JsonValue {
    json!({
        "x": region.x,
        "y": region.y,
        "width": region.width,
        "height": region.height,
    })
}

/// The region the element sent; the whole when it sent none.
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) fn region_of(json: Option<&JsonValue>) -> Region {
    let Some(json) = json.filter(|json| json.is_object()) else {
        return Region::WHOLE;
    };
    Region::new(
        number(json, "x"),
        number(json, "y"),
        number(json, "width"),
        number(json, "height"),
    )
}

/// The data of a `scan` event: `{ codes }`.
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) fn scan_json(codes: &[DetectedBarcode]) -> JsonValue {
    let codes: Vec<JsonValue> = codes
        .iter()
        .map(|code| {
            json!({
                "rawValue": code.raw_value,
                "format": code.format.name(),
                "boundingBox": {
                    "x": code.bounding_box.x,
                    "y": code.bounding_box.y,
                    "width": code.bounding_box.width,
                    "height": code.bounding_box.height,
                },
                "points": code.points.iter().map(|p| json!({ "x": p.x, "y": p.y })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({ "codes": codes })
}

/// The codes of a `scan` event's data; codes of no format this crate
/// offers are left out.
pub(crate) fn codes_of(data: &JsonValue) -> Vec<DetectedBarcode> {
    data.get("codes")
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter_map(code_of)
        .collect()
}

/// A code as TS has it (`{ rawValue, format, boundingBox, points }`);
/// `None` without a text, or of no format this crate offers. A missing
/// box or point list is empty.
pub(crate) fn code_of(code: &JsonValue) -> Option<DetectedBarcode> {
    let format = BarcodeFormat::from_name(code.get("format")?.as_str()?)?;
    let points: Vec<Point> = code
        .get("points")
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .map(|p| Point::new(number(p, "x"), number(p, "y")))
        .collect();
    let bounding_box = code.get("boundingBox").map_or_else(Rect::default, |b| {
        Rect::new(
            number(b, "x"),
            number(b, "y"),
            number(b, "width"),
            number(b, "height"),
        )
    });
    Some(DetectedBarcode {
        raw_value: code.get("rawValue")?.as_str()?.to_owned(),
        format,
        bounding_box,
        points,
    })
}

/// What a `ready` event tells of the camera that started: whether it has a
/// torch, and how far it zooms; none and 1 when it says nothing.
pub(crate) fn ready_of(data: &JsonValue) -> (bool, f32) {
    let torch = data
        .get("torch")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let zoom = data
        .get("maxZoom")
        .and_then(JsonValue::as_f64)
        .map_or(1.0, |zoom| zoom as f32);
    (torch, if zoom >= 1.0 { zoom } else { 1.0 })
}

/// The data of a `ready` event: `{ torch, maxZoom }` (Android's Java
/// builds its own).
#[cfg(any(target_os = "ios", test))]
pub(crate) fn ready_json(torch: bool, max_zoom: f32) -> JsonValue {
    json!({ "torch": torch, "maxZoom": max_zoom })
}

/// A facing as the element sends it: its name.
pub(crate) fn facing_json(facing: CameraFacing) -> JsonValue {
    facing.name().into()
}

/// The facing the element sent; the back camera's when it sent none.
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) fn facing_of(json: Option<&JsonValue>) -> CameraFacing {
    json.and_then(JsonValue::as_str)
        .and_then(CameraFacing::from_name)
        .unwrap_or_default()
}

/// A zoom as the element sends it: 1 (none) for what is not a number of
/// 1 or more.
pub(crate) fn zoom_json(zoom: f32) -> JsonValue {
    json!(if zoom >= 1.0 && zoom.is_finite() {
        zoom
    } else {
        1.0
    })
}

/// The data of an `error` event: `{ code, message }`.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn error_json(code: &str, message: &str) -> JsonValue {
    json!({ "code": code, "message": message })
}

/// Field `name` of an `error` event's data; empty when missing.
pub(crate) fn text(data: &JsonValue, name: &str) -> String {
    data.get(name)
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Field `name` of `json` as a number; 0 when missing.
fn number(json: &JsonValue, name: &str) -> f32 {
    json.get(name).and_then(JsonValue::as_f64).unwrap_or(0.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_cross_as_they_are() {
        let points = vec![
            Point::new(1.5, 2.0),
            Point::new(10.0, 2.5),
            Point::new(9.0, 12.0),
        ];
        let code = DetectedBarcode {
            raw_value: "https://nsh.dev".into(),
            format: BarcodeFormat::DataMatrix,
            bounding_box: Rect::around(&points),
            points,
        };
        let ean = DetectedBarcode {
            raw_value: "9780764544200".into(),
            format: BarcodeFormat::Ean13,
            ..DetectedBarcode::default()
        };
        let codes = vec![code, ean];
        assert_eq!(codes_of(&scan_json(&codes)), codes);
    }

    #[test]
    fn formats_cross_by_their_names() {
        let formats = [
            BarcodeFormat::QrCode,
            BarcodeFormat::Code128,
            BarcodeFormat::UpcE,
        ];
        let json = formats_json(&formats);
        assert_eq!(json, json!(["qr_code", "code_128", "upc_e"]));
        let mut with_unknown = json.clone();
        with_unknown.as_array_mut().unwrap().push(json!("maxicode"));
        assert_eq!(formats_of(Some(&with_unknown)), formats);
        assert!(formats_of(None).is_empty());
    }

    #[test]
    fn the_camera_ready_tells_its_torch_and_zoom() {
        assert_eq!(ready_of(&ready_json(true, 8.0)), (true, 8.0));
        assert_eq!(ready_of(&json!({})), (false, 1.0));
        assert_eq!(ready_of(&json!({ "maxZoom": 0.5 })), (false, 1.0));
    }

    #[test]
    fn facings_and_zooms_cross_by_value() {
        for facing in [CameraFacing::Back, CameraFacing::Front] {
            assert_eq!(facing_of(Some(&facing_json(facing))), facing);
        }
        assert_eq!(facing_of(None), CameraFacing::Back);
        assert_eq!(facing_of(Some(&json!("user"))), CameraFacing::Back);
        assert_eq!(zoom_json(2.5), json!(2.5));
        assert_eq!(zoom_json(0.5), json!(1.0));
        assert_eq!(zoom_json(f32::NAN), json!(1.0));
    }

    #[test]
    fn a_region_crosses_and_none_is_the_whole() {
        let region = Region::new(0.1, 0.25, 0.8, 0.5);
        assert_eq!(region_of(Some(&region_json(region))), region);
        assert_eq!(region_of(None), Region::WHOLE);
        assert_eq!(region_of(Some(&JsonValue::Null)), Region::WHOLE);
    }
}
