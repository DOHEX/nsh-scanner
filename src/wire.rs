//! What crosses between a [`ScannerView`](crate::ScannerView)'s element and
//! its native component, as JSON: the props the element sends (`running`,
//! `paused`, `formats`, `scanArea`, `torch`, `zoom`, `facing`,
//! `tapToFocus`) and the events the component emits (`ready` with what the
//! camera can do, `scan` and `paused` with their codes, `error` with a code
//! and a message).

use nsh_core::JsonValue;
use serde_json::json;

use crate::{
    decode::{DetectedBarcode, Sequence},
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
            let mut json = json!({
                "rawValue": code.raw_value,
                "bytes": code.bytes,
                "format": code.format.name(),
                "gs1": code.gs1,
                "boundingBox": {
                    "x": code.bounding_box.x,
                    "y": code.bounding_box.y,
                    "width": code.bounding_box.width,
                    "height": code.bounding_box.height,
                },
                "points": code.points.iter().map(|p| json!({ "x": p.x, "y": p.y })).collect::<Vec<_>>(),
            });
            if let Some(sequence) = code.sequence {
                json["sequence"] = json!({
                    "index": sequence.index,
                    "total": sequence.total,
                    "parity": sequence.parity,
                });
            }
            json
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

/// A code as TS has it (`{ rawValue, bytes, format, gs1, sequence,
/// boundingBox, points }`); `None` without a text, of no format this crate
/// offers, or with `bytes` or a `sequence` that are none. Missing bytes are
/// the text's UTF-8; a missing `gs1` false; a missing box or point list
/// empty.
pub(crate) fn code_of(code: &JsonValue) -> Option<DetectedBarcode> {
    let format = BarcodeFormat::from_name(code.get("format")?.as_str()?)?;
    let raw_value = code.get("rawValue")?.as_str()?.to_owned();
    let bytes = match code.get("bytes") {
        None | Some(JsonValue::Null) => raw_value.as_bytes().to_vec(),
        Some(bytes) => bytes_of(bytes)?,
    };
    let gs1 = match code.get("gs1") {
        None | Some(JsonValue::Null) => false,
        Some(gs1) => gs1.as_bool()?,
    };
    let sequence = match code.get("sequence") {
        None | Some(JsonValue::Null) => None,
        Some(sequence) => Some(sequence_of(sequence)?),
    };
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
        raw_value,
        bytes,
        format,
        gs1,
        sequence,
        bounding_box,
        points,
    })
}

/// A code's `bytes`: an array of numbers 0 to 255, or the object of its
/// indices a `Uint8Array` crosses to JSON as (`{ "0": 255 }`; `{}` empty),
/// which a test's `app.fake` sends.
fn bytes_of(json: &JsonValue) -> Option<Vec<u8>> {
    let byte = |value: &JsonValue| u8::try_from(value.as_u64()?).ok();
    match json {
        JsonValue::Array(bytes) => bytes.iter().map(byte).collect(),
        JsonValue::Object(bytes) => (0..bytes.len())
            .map(|n| byte(bytes.get(&n.to_string())?))
            .collect(),
        _ => None,
    }
}

/// A code's `sequence`: `{ index, total, parity }`, an index below a total
/// of 1 to 16, a parity of a byte.
fn sequence_of(json: &JsonValue) -> Option<Sequence> {
    let field = |name| u32::try_from(json.get(name)?.as_u64()?).ok();
    let (index, total) = (field("index")?, field("total")?);
    let parity = field("parity")?;
    (index < total && total <= 16 && parity <= 0xff).then(|| Sequence::new(index, total, parity))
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
            bytes: b"https://nsh.dev".to_vec(),
            format: BarcodeFormat::DataMatrix,
            bounding_box: Rect::around(&points),
            points,
            ..DetectedBarcode::default()
        };
        let ean = DetectedBarcode {
            raw_value: "9780764544200".into(),
            bytes: b"9780764544200".to_vec(),
            format: BarcodeFormat::Ean13,
            ..DetectedBarcode::default()
        };
        let binary = DetectedBarcode {
            raw_value: "\0\u{ff}".into(),
            bytes: vec![0x00, 0xff],
            sequence: Some(Sequence::new(1, 3, 0x5a)),
            ..DetectedBarcode::default()
        };
        let gs1 = DetectedBarcode {
            raw_value: "0109501101530003".into(),
            bytes: b"0109501101530003".to_vec(),
            format: BarcodeFormat::Code128,
            gs1: true,
            ..DetectedBarcode::default()
        };
        let codes = vec![code, ean, binary, gs1];
        assert_eq!(codes_of(&scan_json(&codes)), codes);
    }

    #[test]
    fn a_code_without_bytes_holds_its_texts_utf8() {
        let code = code_of(&json!({ "rawValue": "café", "format": "qr_code" })).unwrap();
        assert_eq!(code.bytes, "café".as_bytes());
        assert!(!code.gs1);
        assert_eq!(code.sequence, None);
    }

    #[test]
    fn bytes_and_sequences_that_are_none_are_refused() {
        let code = |extra: JsonValue| {
            let mut json = json!({ "rawValue": "x", "format": "qr_code" });
            json.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            code_of(&json)
        };
        assert_eq!(code(json!({ "bytes": [0, 255] })).unwrap().bytes, [0, 255]);
        // A Uint8Array, as JSON has it.
        assert_eq!(
            code(json!({ "bytes": { "0": 7, "1": 255 } }))
                .unwrap()
                .bytes,
            [7, 255]
        );
        assert_eq!(code(json!({ "bytes": {} })).unwrap().bytes, [0u8; 0]);
        for wrong in [
            json!({ "bytes": [256] }),
            json!({ "bytes": [-1] }),
            json!({ "bytes": "x" }),
            json!({ "bytes": { "1": 7 } }),
            json!({ "gs1": "yes" }),
            json!({ "sequence": { "index": 3, "total": 3, "parity": 0 } }),
            json!({ "sequence": { "index": 0, "total": 17, "parity": 0 } }),
            json!({ "sequence": { "index": 0, "total": 2, "parity": 256 } }),
            json!({ "sequence": { "index": 0, "total": 2 } }),
        ] {
            assert_eq!(code(wrong.clone()), None, "{wrong}");
        }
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
