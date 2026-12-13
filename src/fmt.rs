//! Format specs for interpolation: `"{value:>10}"`, `"{ratio:.1%}"`, `"{n:,}"`, `"{id:05}"`.
//!
//! Grammar (a subset of Python's): `[[fill]align][+][0][width][,][.precision][type]`
//! align: `<` left, `>` right, `^` center. type: d f e x X o b s % ?

use crate::value::Value;

fn group_thousands(digits: &str) -> String {
    let (int_part, rest) = match digits.find('.') {
        Some(i) => (&digits[..i], &digits[i..]),
        None => (digits, ""),
    };
    let mut out = String::new();
    let n = int_part.len();
    for (i, c) in int_part.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.push_str(rest);
    out
}

pub fn format_value(v: &Value, spec: &str) -> Result<String, String> {
    let chars: Vec<char> = spec.chars().collect();
    let bad = || format!("invalid format spec `{}` (expected [[fill]align][+][0][width][,][.precision][type])", spec);
    let mut i = 0;
    let mut fill = ' ';
    let mut align: Option<char> = None;
    if chars.len() >= 2 && matches!(chars[1], '<' | '>' | '^') {
        fill = chars[0];
        align = Some(chars[1]);
        i = 2;
    } else if !chars.is_empty() && matches!(chars[0], '<' | '>' | '^') {
        align = Some(chars[0]);
        i = 1;
    }
    let mut plus = false;
    if chars.get(i) == Some(&'+') {
        plus = true;
        i += 1;
    }
    let mut zero = false;
    if chars.get(i) == Some(&'0') {
        zero = true;
        i += 1;
    }
    let mut width = 0usize;
    while let Some(d) = chars.get(i).and_then(|c| c.to_digit(10)) {
        width = width * 10 + d as usize;
        i += 1;
    }
    let mut comma = false;
    if chars.get(i) == Some(&',') {
        comma = true;
        i += 1;
    }
    let mut precision: Option<usize> = None;
    if chars.get(i) == Some(&'.') {
        i += 1;
        let mut p = 0usize;
        let mut any = false;
        while let Some(d) = chars.get(i).and_then(|c| c.to_digit(10)) {
            p = p * 10 + d as usize;
            i += 1;
            any = true;
        }
        if !any {
            return Err(bad());
        }
        precision = Some(p);
    }
    let ty = chars.get(i).copied();
    if ty.is_some() {
        i += 1;
    }
    if i != chars.len() {
        return Err(bad());
    }
    if width > 10_000 || precision.unwrap_or(0) > 1_000 {
        return Err(format!("format spec `{}` is too large", spec));
    }

    let need_num = |what: &str| -> Result<f64, String> {
        v.as_f64().ok_or_else(|| format!("format `{}` needs a number, got {}", what, v.type_name()))
    };
    let need_int = |what: &str| -> Result<i64, String> {
        match v {
            Value::Int(i) => Ok(*i),
            Value::Float(f) if f.fract() == 0.0 && f.abs() < 9e15 => Ok(*f as i64),
            _ => Err(format!("format `{}` needs an int, got {}", what, v.type_name())),
        }
    };

    // (sign, body, is_numeric)
    let (mut sign, mut body, numeric): (String, String, bool) = match ty {
        None | Some('s') => match (v, precision) {
            (Value::Float(f), Some(p)) if ty.is_none() => {
                (if *f < 0.0 { "-".into() } else { String::new() }, format!("{:.*}", p, f.abs()), true)
            }
            (Value::Float(f), None) if ty.is_none() => {
                let s = crate::value::fmt_float(f.abs());
                (if *f < 0.0 && !f.is_nan() { "-".into() } else { String::new() }, s, true)
            }
            (Value::Int(n), _) if ty.is_none() => {
                (if *n < 0 { "-".into() } else { String::new() }, n.unsigned_abs().to_string(), true)
            }
            (_, Some(p)) => (String::new(), v.display().chars().take(p).collect(), false),
            _ => (String::new(), v.display(), false),
        },
        Some('?') => (String::new(), v.repr(), false),
        Some('d') => {
            let n = need_int("d")?;
            (if n < 0 { "-".into() } else { String::new() }, n.unsigned_abs().to_string(), true)
        }
        Some('f') => {
            let f = need_num("f")?;
            (if f < 0.0 { "-".into() } else { String::new() }, format!("{:.*}", precision.unwrap_or(6), f.abs()), true)
        }
        Some('e') => {
            let f = need_num("e")?;
            (if f < 0.0 { "-".into() } else { String::new() }, format!("{:.*e}", precision.unwrap_or(6), f.abs()), true)
        }
        Some('%') => {
            let f = need_num("%")? * 100.0;
            (
                if f < 0.0 { "-".into() } else { String::new() },
                format!("{:.*}%", precision.unwrap_or(6), f.abs()),
                true,
            )
        }
        Some(t @ ('x' | 'X' | 'o' | 'b')) => {
            let n = need_int(&t.to_string())?;
            let a = n.unsigned_abs();
            let s = match t {
                'x' => format!("{:x}", a),
                'X' => format!("{:X}", a),
                'o' => format!("{:o}", a),
                _ => format!("{:b}", a),
            };
            (if n < 0 { "-".into() } else { String::new() }, s, true)
        }
        Some(_) => return Err(bad()),
    };
    if comma {
        if !numeric {
            return Err(format!("format `,` needs a number, got {}", v.type_name()));
        }
        body = group_thousands(&body);
    }
    if plus && numeric && sign.is_empty() {
        sign = "+".to_string();
    }
    let len = sign.chars().count() + body.chars().count();
    if len >= width {
        return Ok(format!("{}{}", sign, body));
    }
    let pad = width - len;
    if zero && numeric && align.is_none() {
        return Ok(format!("{}{}{}", sign, "0".repeat(pad), body));
    }
    let fill_str = |n: usize| fill.to_string().repeat(n);
    Ok(match align.unwrap_or(if numeric { '>' } else { '<' }) {
        '<' => format!("{}{}{}", sign, body, fill_str(pad)),
        '^' => format!("{}{}{}{}", fill_str(pad / 2), sign, body, fill_str(pad - pad / 2)),
        _ => format!("{}{}{}", fill_str(pad), sign, body),
    })
}
