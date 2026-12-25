use nsh_core::JsonValue;
use serde_json::json;

use crate::{
    decode::{DetectedBarcode, Sequence},
    facing::CameraFacing,
    format::BarcodeFormat,
    geometry::{Point, Rect},
};

pub(crate) fn formats_json(formats: &[BarcodeFormat]) -> JsonValue {
    formats.iter().map(|format| format.name()).collect()
}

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

fn sequence_of(json: &JsonValue) -> Option<Sequence> {
    let field = |name| u32::try_from(json.get(name)?.as_u64()?).ok();
    let (index, total) = (field("index")?, field("total")?);
    let parity = field("parity")?;
    (index < total && total <= 16 && parity <= 0xff).then(|| Sequence::new(index, total, parity))
}

pub(crate) fn facing_json(facing: CameraFacing) -> JsonValue {
    facing.name().into()
}

pub(crate) fn zoom_json(zoom: f32) -> JsonValue {
    json!(if zoom >= 1.0 && zoom.is_finite() {
        zoom
    } else {
        1.0
    })
}

fn number(json: &JsonValue, name: &str) -> f32 {
    json.get(name).and_then(JsonValue::as_f64).unwrap_or(0.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
