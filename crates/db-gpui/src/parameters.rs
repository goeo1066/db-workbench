use db_core::{
    CoreError, CoreResult,
    jdbc::{Parameter, Value},
};
use gpui_kit::{
    component::{IndexPath, input::InputState, select::SelectState},
    *,
};

pub const KINDS: &[&str] = &[
    "Text",
    "NULL",
    "Boolean",
    "Integer",
    "Big integer",
    "Decimal",
    "Float",
    "Date",
    "Time",
    "Timestamp",
    "Timestamp with zone",
    "Binary (hex)",
];

pub struct ParameterInput {
    pub kind: Entity<SelectState<Vec<&'static str>>>,
    pub value: Entity<InputState>,
}
impl ParameterInput {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            kind: cx
                .new(|cx| SelectState::new(KINDS.to_vec(), Some(IndexPath::default()), window, cx)),
            value: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Value; never written to SQL history")
            }),
        }
    }
    pub fn parameter(&self, index: u32, cx: &App) -> CoreResult<Parameter> {
        let kind = self
            .kind
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or("Text");
        parse_parameter(index, kind, self.value.read(cx).value().as_ref())
    }
}

fn invalid() -> CoreError {
    CoreError::Validation("A parameter has an invalid value for its selected type".into())
}
/// Pure conversion preserves exact numeric text. Error messages never echo values.
pub fn parse_parameter(index: u32, kind: &str, text: &str) -> CoreResult<Parameter> {
    if text.len() > 1024 * 1024 {
        return Err(CoreError::Validation(
            "A parameter exceeds the 1 MiB limit".into(),
        ));
    }
    let (value, sql_type, scale_or_length) = match kind {
        "NULL" => (Value::Null, 12, 0),
        "Boolean" => (
            Value::Boolean(match text.trim().to_ascii_lowercase().as_str() {
                "true" => true,
                "false" => false,
                _ => return Err(invalid()),
            }),
            16,
            0,
        ),
        "Integer" => (
            Value::Int32(text.trim().parse().map_err(|_| invalid())?),
            4,
            0,
        ),
        "Big integer" => (
            Value::Int64(text.trim().parse().map_err(|_| invalid())?),
            -5,
            0,
        ),
        "Float" => {
            let value: f64 = text.trim().parse().map_err(|_| invalid())?;
            if !value.is_finite() {
                return Err(invalid());
            }
            (Value::Float64(value), 8, 0)
        }
        "Decimal" => {
            let text = text.trim();
            let scale = decimal_scale(text)?;
            (Value::Decimal(text.to_owned()), 3, scale)
        }
        "Date" => (Value::Date(text.to_owned()), 91, 0),
        "Time" => (Value::Time(text.to_owned()), 92, 0),
        "Timestamp" => (Value::Timestamp(text.to_owned()), 93, 0),
        "Timestamp with zone" => (Value::TimestampTz(text.to_owned()), 2014, 0),
        "Binary (hex)" => {
            let hex: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
            if !hex.len().is_multiple_of(2) || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| invalid()))
                .collect::<CoreResult<Vec<_>>>()?;
            let length = i32::try_from(bytes.len()).map_err(|_| invalid())?;
            (Value::Bytes(bytes), -3, length)
        }
        "Text" => (Value::Text(text.to_owned()), 12, 0),
        _ => return Err(invalid()),
    };
    Ok(Parameter {
        index,
        value,
        sql_type,
        scale_or_length,
        type_name: None,
    })
}
fn decimal_scale(text: &str) -> CoreResult<i32> {
    let (base, exponent) = if let Some((base, exp)) = text.split_once(['e', 'E']) {
        (base, exp.parse::<i32>().map_err(|_| invalid())?)
    } else {
        (text, 0)
    };
    let unsigned = base.strip_prefix(['-', '+']).unwrap_or(base);
    if unsigned.is_empty()
        || unsigned.chars().filter(|&c| c == '.').count() > 1
        || !unsigned.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        || !unsigned.bytes().any(|c| c.is_ascii_digit())
    {
        return Err(invalid());
    }
    let fraction = unsigned
        .split_once('.')
        .map(|(_, right)| right.len())
        .unwrap_or(0);
    i32::try_from(fraction)
        .ok()
        .and_then(|fraction| fraction.checked_sub(exponent))
        .filter(|scale| (-10000..=10000).contains(scale))
        .ok_or_else(invalid)
}
#[cfg(test)]
mod tests {
    use super::{decimal_scale, parse_parameter};
    use db_core::jdbc::Value;
    #[test]
    fn exact_parameters_preserve_big_values_and_null() {
        let parameter = parse_parameter(1, "Big integer", "9007199254740993").unwrap();
        assert_eq!(parameter.value, Value::Int64(9007199254740993));
        let parameter = parse_parameter(2, "Decimal", "12345678901234567890.00100").unwrap();
        assert_eq!(
            parameter.value,
            Value::Decimal("12345678901234567890.00100".into())
        );
        assert_eq!(parameter.scale_or_length, 5);
        assert_eq!(
            parse_parameter(3, "NULL", "secret ignored").unwrap().value,
            Value::Null
        );
        assert_eq!(
            parse_parameter(4, "Text", "").unwrap().value,
            Value::Text(String::new())
        );
    }
    #[test]
    fn decimal_exponents_and_invalid_values() {
        assert_eq!(decimal_scale("-1.2500e2").unwrap(), 2);
        assert_eq!(decimal_scale("2e-3").unwrap(), 3);
        for value in [".", "1.2.3", "NaN", "1e999999999999", "secret"] {
            assert!(decimal_scale(value).is_err());
        }
        let error = parse_parameter(1, "Integer", "sensitive-value")
            .unwrap_err()
            .to_string();
        assert!(!error.contains("sensitive-value"));
        assert!(parse_parameter(1, "Float", "NaN").is_err());
    }
    #[test]
    fn binary_hex_is_exact_and_checked() {
        assert_eq!(
            parse_parameter(1, "Binary (hex)", "00 ff 7A")
                .unwrap()
                .value,
            Value::Bytes(vec![0, 255, 122])
        );
        assert!(parse_parameter(1, "Binary (hex)", "0").is_err());
        assert!(parse_parameter(1, "Binary (hex)", "한글").is_err());
    }
}
