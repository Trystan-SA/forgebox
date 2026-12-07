use std::collections::HashSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

pub const MAX_FIELDS: usize = 30;
pub const MAX_KEY: usize = 40;
pub const MAX_LABEL: usize = 80;
pub const MAX_OPTIONS: usize = 20;
pub const MAX_OPTION: usize = 60;
pub const MAX_TEXT: usize = 2_000;
pub const MAX_LONG_TEXT: usize = 100_000;
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_IMAGES_BYTES: usize = 10 * 1024 * 1024;
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    LongText,
    Number,
    Choice,
    Image,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Form {
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("a form has at most {MAX_FIELDS} fields")]
    TooManyFields,
    #[error(
        "field key must be lowercase letters, digits and underscores, starting with a letter, at most {MAX_KEY} characters (key: {0:?})"
    )]
    BadKey(String),
    #[error("field key listed twice: {0}")]
    KeyRepeated(String),
    #[error("field {0:?} needs a label of at most {MAX_LABEL} characters")]
    BadLabel(String),
    #[error("field {0:?} offers at most {MAX_OPTIONS} choices")]
    TooManyOptions(String),
    #[error("field {0:?} needs choices, each at most {MAX_OPTION} characters and none twice")]
    BadOptions(String),
    #[error("field {0:?} has choices, which only a choice field offers")]
    OptionsNotAllowed(String),
    #[error("unknown field: {0}")]
    UnknownField(String),
    #[error("{0} is required")]
    Required(String),
    #[error("{0} is too long")]
    TooLong(String),
    #[error("{0} must be a number")]
    NotANumber(String),
    #[error("{label} must be one of the choices (got {value:?})")]
    NotAChoice { label: String, value: String },
    #[error("{label}: {reason}")]
    BadImage { label: String, reason: &'static str },
    #[error("images are at most 10 MB together")]
    TooMuchImage,
    #[error("{0} must be text")]
    NotText(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Submission {
    pub payload: Value,
    pub attachments: Vec<Attachment>,
    pub text: String,
    pub title: String,
}

#[derive(Deserialize)]
struct Upload {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "type")]
    media_type: String,
    #[serde(default)]
    data: String,
}

fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && key.len() <= MAX_KEY
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn size_label(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

impl Form {
    pub fn new(fields: Vec<Field>) -> Result<Self, Error> {
        if fields.len() > MAX_FIELDS {
            return Err(Error::TooManyFields);
        }
        let mut keys = HashSet::new();
        let mut cleaned = Vec::with_capacity(fields.len());
        for mut field in fields {
            field.key = field.key.trim().to_owned();
            if !valid_key(&field.key) {
                return Err(Error::BadKey(field.key));
            }
            if !keys.insert(field.key.clone()) {
                return Err(Error::KeyRepeated(field.key));
            }
            field.label = field.label.trim().to_owned();
            if field.label.is_empty() || field.label.chars().count() > MAX_LABEL {
                return Err(Error::BadLabel(field.key));
            }
            Self::check_options(&mut field)?;
            cleaned.push(field);
        }
        Ok(Self { fields: cleaned })
    }

    fn check_options(field: &mut Field) -> Result<(), Error> {
        if field.kind != FieldKind::Choice {
            if !field.options.is_empty() {
                return Err(Error::OptionsNotAllowed(field.key.clone()));
            }
            return Ok(());
        }
        if field.options.len() > MAX_OPTIONS {
            return Err(Error::TooManyOptions(field.key.clone()));
        }
        let mut seen = HashSet::new();
        for option in &mut field.options {
            *option = option.trim().to_owned();
            if option.is_empty()
                || option.chars().count() > MAX_OPTION
                || !seen.insert(option.clone())
            {
                return Err(Error::BadOptions(field.key.clone()));
            }
        }
        if field.options.is_empty() {
            return Err(Error::BadOptions(field.key.clone()));
        }
        Ok(())
    }

    pub fn submit(&self, values: &Map<String, Value>) -> Result<Submission, Error> {
        if let Some(unknown) = values
            .keys()
            .find(|key| !self.fields.iter().any(|f| &f.key == *key))
        {
            return Err(Error::UnknownField(unknown.clone()));
        }
        let mut payload = Map::new();
        let mut attachments = Vec::new();
        let mut lines = Vec::new();
        let mut title = String::new();
        let mut total = 0_usize;
        for field in &self.fields {
            let given = values.get(&field.key).filter(|v| !v.is_null());
            let Some(value) = given else {
                if field.required {
                    return Err(Error::Required(field.label.clone()));
                }
                continue;
            };
            let (stored, shown) = match field.kind {
                FieldKind::Text | FieldKind::LongText | FieldKind::Choice => {
                    let Value::String(text) = value else {
                        return Err(Error::NotText(field.label.clone()));
                    };
                    if text.trim().is_empty() {
                        if field.required {
                            return Err(Error::Required(field.label.clone()));
                        }
                        continue;
                    }
                    Self::check_text(field, text)?;
                    if title.is_empty() && field.kind != FieldKind::Choice {
                        title = crate::work::title_of(text);
                    }
                    (Value::String(text.clone()), text.clone())
                }
                FieldKind::Number => {
                    let number = Self::number(field, value)?;
                    let shown = number.to_string();
                    (Value::Number(number), shown)
                }
                FieldKind::Image => {
                    let (attachment, stored) = Self::image(field, value)?;
                    total += attachment.bytes.len();
                    if total > MAX_IMAGES_BYTES {
                        return Err(Error::TooMuchImage);
                    }
                    let shown = format!(
                        "{} ({}, {})",
                        attachment.name,
                        attachment.media_type,
                        size_label(attachment.bytes.len())
                    );
                    attachments.push(attachment);
                    (stored, shown)
                }
            };
            lines.push(format!("{}: {shown}", field.label));
            payload.insert(field.key.clone(), stored);
        }
        if title.is_empty() {
            "Form request".clone_into(&mut title);
        }
        Ok(Submission {
            payload: Value::Object(payload),
            attachments,
            text: lines.join("\n"),
            title,
        })
    }

    fn check_text(field: &Field, text: &str) -> Result<(), Error> {
        let limit = match field.kind {
            FieldKind::LongText => MAX_LONG_TEXT,
            _ => MAX_TEXT,
        };
        if field.kind != FieldKind::Choice && text.chars().count() > limit {
            return Err(Error::TooLong(field.label.clone()));
        }
        if field.kind == FieldKind::Choice && !field.options.iter().any(|o| o == text) {
            return Err(Error::NotAChoice {
                label: field.label.clone(),
                value: text.to_owned(),
            });
        }
        Ok(())
    }

    fn number(field: &Field, value: &Value) -> Result<Number, Error> {
        let bad = || Error::NotANumber(field.label.clone());
        match value {
            Value::Number(number) => Ok(number.clone()),
            Value::String(text) => {
                let text = text.trim();
                if let Ok(int) = text.parse::<i64>() {
                    return Ok(Number::from(int));
                }
                text.parse::<f64>()
                    .ok()
                    .and_then(Number::from_f64)
                    .ok_or_else(bad)
            }
            _ => Err(bad()),
        }
    }

    fn image(field: &Field, value: &Value) -> Result<(Attachment, Value), Error> {
        let bad = |reason| Error::BadImage {
            label: field.label.clone(),
            reason,
        };
        let upload: Upload = serde_json::from_value(value.clone())
            .map_err(|_| bad("expected name, type and data"))?;
        if !IMAGE_TYPES.contains(&upload.media_type.as_str()) {
            return Err(bad("must be a png, jpeg, gif or webp image"));
        }
        if upload.name.trim().is_empty() || upload.name.chars().count() > 200 {
            return Err(bad("needs a file name of at most 200 characters"));
        }
        if upload.data.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 + 4 {
            return Err(bad("is larger than 5 MB"));
        }
        let bytes = STANDARD
            .decode(upload.data.as_bytes())
            .map_err(|_| bad("is not valid base64"))?;
        if bytes.is_empty() {
            return Err(bad("is empty"));
        }
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(bad("is larger than 5 MB"));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let stored = serde_json::json!({
            "name": upload.name.trim(),
            "type": upload.media_type,
            "size": bytes.len(),
            "attachment": id,
        });
        Ok((
            Attachment {
                id,
                name: upload.name.trim().to_owned(),
                media_type: upload.media_type,
                bytes,
            },
            stored,
        ))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn field(key: &str, kind: FieldKind) -> Field {
        Field {
            key: key.into(),
            label: key.to_uppercase(),
            kind,
            required: false,
            options: vec![],
        }
    }

    fn choice(key: &str, options: &[&str]) -> Field {
        Field {
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            ..field(key, FieldKind::Choice)
        }
    }

    fn form() -> Form {
        Form::new(vec![
            Field {
                required: true,
                ..field("title", FieldKind::Text)
            },
            field("details", FieldKind::LongText),
            field("count", FieldKind::Number),
            choice("kind", &["bug", "idea"]),
            field("shot", FieldKind::Image),
        ])
        .unwrap()
    }

    fn values(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    const PNG: &str = "iVBORw0KGgo=";

    #[rstest]
    #[case::too_many((0..31).map(|i| field(&format!("f{i}"), FieldKind::Text)).collect(), Error::TooManyFields)]
    #[case::upper_key(vec![field("Title", FieldKind::Text)], Error::BadKey("Title".into()))]
    #[case::digit_first(vec![field("1a", FieldKind::Text)], Error::BadKey("1a".into()))]
    #[case::dash(vec![field("a-b", FieldKind::Text)], Error::BadKey("a-b".into()))]
    #[case::empty_key(vec![field(" ", FieldKind::Text)], Error::BadKey(String::new()))]
    #[case::long_key(vec![field(&"k".repeat(41), FieldKind::Text)], Error::BadKey("k".repeat(41)))]
    #[case::repeated(vec![field("a", FieldKind::Text), field("a", FieldKind::Number)], Error::KeyRepeated("a".into()))]
    #[case::no_label(vec![Field { label: " ".into(), ..field("a", FieldKind::Text) }], Error::BadLabel("a".into()))]
    #[case::long_label(vec![Field { label: "l".repeat(81), ..field("a", FieldKind::Text) }], Error::BadLabel("a".into()))]
    #[case::choice_without_options(vec![choice("a", &[])], Error::BadOptions("a".into()))]
    #[case::blank_option(vec![choice("a", &["x", " "])], Error::BadOptions("a".into()))]
    #[case::repeated_option(vec![choice("a", &["x", "x"])], Error::BadOptions("a".into()))]
    #[case::too_many_options(vec![choice("a", &(0..21).map(|i| format!("o{i}")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>())], Error::TooManyOptions("a".into()))]
    #[case::options_on_text(vec![Field { options: vec!["x".into()], ..field("a", FieldKind::Text) }], Error::OptionsNotAllowed("a".into()))]
    fn a_form_is_refused_when_it_breaks_a_rule(#[case] fields: Vec<Field>, #[case] error: Error) {
        assert_eq!(Form::new(fields), Err(error));
    }

    #[test]
    fn a_form_is_cleaned_and_may_be_empty() {
        let built = Form::new(vec![Field {
            label: " Kind ".into(),
            ..choice(" kind ", &[" bug ", "idea"])
        }])
        .unwrap();
        assert_eq!(built.fields[0].key, "kind");
        assert_eq!(built.fields[0].label, "Kind");
        assert_eq!(built.fields[0].options, ["bug", "idea"]);
        assert_eq!(Form::new(vec![]).unwrap().fields.len(), 0);
    }

    #[test]
    fn a_submission_becomes_a_json_payload_a_readable_text_and_a_title() {
        let sent = form()
            .submit(&values(json!({
                "title": "Cart returns 500\nsecond line",
                "details": "Steps:\n1. add nothing",
                "count": "3",
                "kind": "bug",
                "shot": {"name": "cart.png", "type": "image/png", "data": PNG},
            })))
            .unwrap();
        assert_eq!(sent.title, "Cart returns 500");
        assert_eq!(sent.attachments.len(), 1);
        let attachment = &sent.attachments[0];
        assert_eq!(attachment.bytes, STANDARD.decode(PNG).unwrap());
        assert_eq!(
            sent.payload,
            json!({
                "title": "Cart returns 500\nsecond line",
                "details": "Steps:\n1. add nothing",
                "count": 3,
                "kind": "bug",
                "shot": {"name": "cart.png", "type": "image/png", "size": 8, "attachment": attachment.id},
            })
        );
        assert_eq!(
            sent.text,
            "TITLE: Cart returns 500\nsecond line\nDETAILS: Steps:\n1. add nothing\nCOUNT: 3\nKIND: bug\nSHOT: cart.png (image/png, 8 B)"
        );
    }

    #[test]
    fn an_empty_optional_field_is_left_out_and_the_title_has_a_fallback() {
        let only_choice = Form::new(vec![choice("kind", &["bug"])]).unwrap();
        let sent = only_choice.submit(&values(json!({"kind": "bug"}))).unwrap();
        assert_eq!(sent.title, "Form request");
        let sent = form()
            .submit(&values(
                json!({"title": "t", "details": "  ", "count": null}),
            ))
            .unwrap();
        assert_eq!(sent.payload, json!({"title": "t"}));
    }

    #[rstest]
    #[case(json!({}), Error::Required("TITLE".into()))]
    #[case(json!({"title": " "}), Error::Required("TITLE".into()))]
    #[case(json!({"title": 3}), Error::NotText("TITLE".into()))]
    #[case(json!({"title": "t", "extra": 1}), Error::UnknownField("extra".into()))]
    #[case(json!({"title": "t".repeat(2001)}), Error::TooLong("TITLE".into()))]
    #[case(json!({"title": "t", "details": "d".repeat(100_001)}), Error::TooLong("DETAILS".into()))]
    #[case(json!({"title": "t", "count": "many"}), Error::NotANumber("COUNT".into()))]
    #[case(json!({"title": "t", "count": true}), Error::NotANumber("COUNT".into()))]
    #[case(json!({"title": "t", "kind": "other"}), Error::NotAChoice { label: "KIND".into(), value: "other".into() })]
    fn a_submission_is_refused_when_it_breaks_a_rule(#[case] given: Value, #[case] error: Error) {
        assert_eq!(form().submit(&values(given)), Err(error));
    }

    #[rstest]
    #[case(json!("x"), "expected name, type and data")]
    #[case(json!({"name": "a.svg", "type": "image/svg+xml", "data": PNG}), "must be a png, jpeg, gif or webp image")]
    #[case(json!({"name": " ", "type": "image/png", "data": PNG}), "needs a file name of at most 200 characters")]
    #[case(json!({"name": "a.png", "type": "image/png", "data": "!!"}), "is not valid base64")]
    #[case(json!({"name": "a.png", "type": "image/png", "data": ""}), "is empty")]
    fn a_bad_image_is_refused(#[case] shot: Value, #[case] reason: &'static str) {
        let error = form()
            .submit(&values(json!({"title": "t", "shot": shot})))
            .unwrap_err();
        assert_eq!(
            error,
            Error::BadImage {
                label: "SHOT".into(),
                reason
            }
        );
    }

    #[test]
    fn images_are_limited_each_and_together() {
        let big = STANDARD.encode(vec![1_u8; MAX_IMAGE_BYTES + 1]);
        let error = form()
            .submit(&values(
                json!({"title": "t", "shot": {"name": "a.png", "type": "image/png", "data": big}}),
            ))
            .unwrap_err();
        assert!(matches!(
            error,
            Error::BadImage {
                reason: "is larger than 5 MB",
                ..
            }
        ));

        let four = Form::new(
            (0..3)
                .map(|i| field(&format!("s{i}"), FieldKind::Image))
                .collect(),
        )
        .unwrap();
        let data = STANDARD.encode(vec![1_u8; 4 * 1024 * 1024]);
        let shot = json!({"name": "a.png", "type": "image/png", "data": data});
        assert_eq!(
            four.submit(&values(json!({"s0": shot, "s1": shot, "s2": shot}))),
            Err(Error::TooMuchImage)
        );
        assert!(
            four.submit(&values(json!({"s0": shot, "s1": shot})))
                .is_ok()
        );
    }

    #[rstest]
    #[case(json!(3), 3.0)]
    #[case(json!("3.5"), 3.5)]
    #[case(json!(" -2 "), -2.0)]
    fn numbers_are_read_from_numbers_and_text(#[case] given: Value, #[case] expected: f64) {
        let only = Form::new(vec![field("n", FieldKind::Number)]).unwrap();
        let sent = only.submit(&values(json!({"n": given}))).unwrap();
        assert_eq!(sent.payload["n"].as_f64(), Some(expected));
    }

    #[test]
    fn a_form_round_trips_through_json() {
        let text = serde_json::to_string(&form()).unwrap();
        assert_eq!(serde_json::from_str::<Form>(&text).unwrap(), form());
    }
}
