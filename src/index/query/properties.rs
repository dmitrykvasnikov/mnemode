use super::dates::{Window, calendar_range};
use crate::{
    PropertyType, PropertyValue, ScalarType,
    domain::{name_key, valid_short_id},
};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde_json::Number;
use std::{cmp::Ordering, ops::RangeInclusive};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Operator {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Operator {
    pub fn parse(raw: &str) -> Option<(Self, usize)> {
        let prefix = raw
            .bytes()
            .take_while(|b| matches!(b, b'<' | b'>' | b'=' | b'!'))
            .count();
        let operator = match &raw[..prefix] {
            "" | "=" => Self::Eq,
            "!=" => Self::Ne,
            "<" => Self::Lt,
            "<=" => Self::Le,
            ">" => Self::Gt,
            ">=" => Self::Ge,
            _ => return None,
        };
        Some((operator, prefix))
    }

    fn accepts(self, order: Ordering) -> bool {
        match self {
            Self::Eq => order.is_eq(),
            Self::Ne => order.is_ne(),
            Self::Lt => order.is_lt(),
            Self::Le => order.is_le(),
            Self::Gt => order.is_gt(),
            Self::Ge => order.is_ge(),
        }
    }
}

pub(super) enum PropertyTest {
    Text(String),
    Number(Operator, Number),
    NumberRange(Number, Number),
    Boolean(bool),
    Date(RangeInclusive<Date>),
    DateTime(Window),
    Url(String),
    Note(String),
}

impl PropertyTest {
    pub fn compile(
        kind: PropertyType,
        op: Operator,
        value: &str,
        now: Timestamp,
        zone: &TimeZone,
    ) -> Result<Self, &'static str> {
        let (PropertyType::Scalar(kind) | PropertyType::List(kind)) = kind;
        if kind != ScalarType::Number && op != Operator::Eq {
            return Err(
                "comparison operators apply to numeric properties; use field:value for this field",
            );
        }
        Ok(match kind {
            ScalarType::Number if op == Operator::Eq && value.contains("..") => {
                let (lower, upper) = value.split_once("..").expect("checked range");
                let (lower, upper) = (number(lower)?, number(upper)?);
                if compare(&lower, &upper).is_gt() {
                    return Err("put the smaller number first in the inclusive range");
                }
                Self::NumberRange(lower, upper)
            }
            ScalarType::Number => Self::Number(op, number(value)?),
            ScalarType::Boolean if value.eq_ignore_ascii_case("true") => Self::Boolean(true),
            ScalarType::Boolean if value.eq_ignore_ascii_case("false") => Self::Boolean(false),
            ScalarType::Boolean => return Err("use true or false for a boolean property"),
            ScalarType::Text => Self::Text(name_key(value)?),
            ScalarType::Date => Self::Date(calendar_range(value)?),
            ScalarType::DateTime => Self::DateTime(Window::parse(value, now, zone)?),
            ScalarType::Url => Self::Url(value.to_owned()),
            ScalarType::Note if valid_short_id(value) => Self::Note(value.to_owned()),
            ScalarType::Note => return Err("use a full note ID for a note property"),
        })
    }

    pub fn matches(&self, item: &PropertyValue) -> bool {
        match (self, item) {
            (_, PropertyValue::List(items)) => items.iter().any(|item| self.matches(item)),
            (Self::Text(key), PropertyValue::Text(value)) => name_key(value).as_ref() == Ok(key),
            (Self::Number(op, expected), PropertyValue::Number(value)) => {
                op.accepts(compare(value, expected))
            }
            (Self::NumberRange(first, last), PropertyValue::Number(value)) => {
                !compare(value, first).is_lt() && !compare(value, last).is_gt()
            }
            (Self::Boolean(expected), PropertyValue::Boolean(value)) => expected == value,
            (Self::Date(range), PropertyValue::Date(value)) => {
                value.parse().is_ok_and(|date| range.contains(&date))
            }
            (Self::DateTime(window), PropertyValue::DateTime(value)) => window.contains(value),
            (Self::Url(expected), PropertyValue::Url(value))
            | (Self::Note(expected), PropertyValue::Note(value)) => expected == value,
            _ => false,
        }
    }
}

fn number(value: &str) -> Result<Number, &'static str> {
    value
        .parse()
        .ok()
        .or_else(|| Number::from_f64(value.parse().ok()?))
        .ok_or("use a finite number, for example 9 or -2.5")
}

// Preserve stored 64-bit integers when comparing against integers or floats.
fn compare(left: &Number, right: &Number) -> Ordering {
    let integer = |n: &Number| {
        n.as_i64()
            .map(i128::from)
            .or_else(|| n.as_u64().map(i128::from))
    };
    let float = |n: &Number| n.as_f64().expect("JSON numbers are finite");
    let mixed = |int: i128, f: f64| {
        int.cmp(&(f as i128)).then_with(|| {
            if f.fract() > 0.0 {
                Ordering::Less
            } else if f.fract() < 0.0 {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        })
    };
    match (integer(left), integer(right)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(a), None) => mixed(a, float(right)),
        (None, Some(b)) => mixed(b, float(left)).reverse(),
        (None, None) => float(left)
            .partial_cmp(&float(right))
            .expect("finite JSON numbers"),
    }
}
