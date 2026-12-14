//! The native dialogs the editor shows: the Resize & Compress form and the stroke color list.
//! Their answers come back as editor input on the document that showed them.

use std::collections::BTreeMap;

use creso_extension_api::dialog::{Dialog, Field, FieldKind, Input, Pick, PickItem};
use serde_json::Value;

use crate::annotation::AnnotationColor;
use crate::types::{RasterFormat, ResizeSettings};

/// Token of the Resize & Compress form.
pub(crate) const RESIZE: &str = "resize";
/// Token of the color list.
pub(crate) const COLOR: &str = "color";

/// Initial size in percent, as Image Editor 1.0 started its slider.
const DEFAULT_SCALE: u8 = 75;
/// Initial JPEG quality in percent.
const DEFAULT_QUALITY: u8 = 80;

fn percent(id: &str, label: &str, default: u8) -> Field {
    Field {
        id: id.into(),
        label: label.into(),
        kind: FieldKind::Number {
            min: Some(1.0),
            max: Some(100.0),
        },
        default: Some(Value::from(default)),
        error: None,
    }
}

/// The Resize & Compress form: the size in percent and, for JPEG, the quality.
pub(crate) fn resize(format: RasterFormat) -> Dialog {
    let mut fields = vec![percent("scale", "Size (%)", DEFAULT_SCALE)];
    if format == RasterFormat::Jpeg {
        fields.push(percent("quality", "JPEG quality (%)", DEFAULT_QUALITY));
    }
    Dialog::Input(Input {
        token: RESIZE.into(),
        title: "Resize & Compress".into(),
        fields,
    })
}

/// The settings a submitted Resize & Compress form names, or `None` when a value is missing
/// or out of range.
pub(crate) fn resize_settings(
    values: &BTreeMap<String, Value>,
    format: RasterFormat,
) -> Option<ResizeSettings> {
    let value = |id: &str| -> Option<u8> {
        let number = values.get(id)?.as_f64()?.round();
        (1.0..=100.0)
            .contains(&number)
            .then(|| num_traits::cast(number))
            .flatten()
    };
    let jpeg_quality = match format {
        RasterFormat::Png => None,
        RasterFormat::Jpeg => Some(value("quality")?),
    };
    Some(ResizeSettings {
        scale_percent: value("scale")?,
        jpeg_quality,
    })
}

/// The stroke colors to pick from, the current one first.
pub(crate) fn color(current: AnnotationColor) -> Dialog {
    let items = std::iter::once(current)
        .chain(
            AnnotationColor::ALL
                .into_iter()
                .filter(|color| *color != current),
        )
        .map(|color| PickItem {
            id: color.id().into(),
            label: color.label().into(),
            detail: (color == current).then(|| "Current color".into()),
        })
        .collect();
    Dialog::Pick(Pick {
        token: COLOR.into(),
        title: "Stroke color".into(),
        placeholder: None,
        items,
        multiple: false,
    })
}

/// The color a picked list item names.
pub(crate) fn picked_color(id: &str) -> Option<AnnotationColor> {
    AnnotationColor::from_id(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, f64)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(id, value)| ((*id).to_owned(), Value::from(*value)))
            .collect()
    }

    #[test]
    fn forms_are_valid_and_ask_for_quality_only_for_jpeg() -> Result<(), &'static str> {
        for (format, fields) in [(RasterFormat::Png, 1), (RasterFormat::Jpeg, 2)] {
            let dialog = resize(format);
            assert_eq!(dialog.validate(), Ok(()));
            let Dialog::Input(form) = dialog else {
                return Err("expected a form");
            };
            assert_eq!(form.fields.len(), fields);
        }
        assert_eq!(color(AnnotationColor::Blue).validate(), Ok(()));
        Ok(())
    }

    #[test]
    fn submitted_values_become_settings() {
        assert_eq!(
            resize_settings(&values(&[("scale", 49.6)]), RasterFormat::Png),
            Some(ResizeSettings {
                scale_percent: 50,
                jpeg_quality: None
            })
        );
        assert_eq!(
            resize_settings(
                &values(&[("scale", 100.0), ("quality", 30.0)]),
                RasterFormat::Jpeg
            ),
            Some(ResizeSettings {
                scale_percent: 100,
                jpeg_quality: Some(30)
            })
        );
        assert_eq!(
            resize_settings(&values(&[("scale", 50.0)]), RasterFormat::Jpeg),
            None
        );
        assert_eq!(
            resize_settings(&values(&[("scale", 0.0)]), RasterFormat::Png),
            None
        );
    }

    #[test]
    fn the_current_color_comes_first() -> Result<(), &'static str> {
        let Dialog::Pick(list) = color(AnnotationColor::Black) else {
            return Err("expected a pick list");
        };
        assert_eq!(
            list.items.first().map(|item| item.id.as_str()),
            Some("black")
        );
        assert_eq!(list.items.len(), AnnotationColor::ALL.len());
        assert_eq!(picked_color("yellow"), Some(AnnotationColor::Yellow));
        Ok(())
    }
}
