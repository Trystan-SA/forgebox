//! A small YAML writer that reproduces the output of `gopkg.in/yaml.v3`
//! (indent 2) for the documents the gateway emits: block mappings and
//! sequences, flow sequences of integers, and scalars.
//!
//! `GET /api/v1/automations/{id}/yaml` is part of the API (specs 7.2.2), and
//! the text a human reads or diffs must not change with the language of the
//! backend. Serde-based YAML crates differ from yaml.v3 in sequence
//! indentation, key order, quoting and folding, so the pieces of yaml.v3 that
//! decide those are ported here: the natural key sort, the scalar resolver
//! (which strings need quotes), libyaml's scalar analysis and style choice,
//! and the plain, single-quoted, double-quoted and literal writers.
//!
//! yaml.v3 never folds long lines (verified against the Go output), so no
//! line breaking is done here.
//!
//! Not ported: the document-end marker libyaml may add after a `|+` scalar,
//! and non-UTF-8 strings (not representable in Rust).

use serde_json::Value;

const INDENT: usize = 2;

/// A node of the document to write.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number, written like Go's `strconv.FormatFloat(f, 'g', -1, 64)`.
    Float(f64),
    /// An integer.
    Int(i64),
    /// A string.
    Str(String),
    /// A block sequence (`[]` when empty).
    Seq(Vec<Node>),
    /// A block mapping in the given order (`{}` when empty).
    Map(Vec<(String, Node)>),
    /// A flow sequence of integers: `[1, 2]`.
    FlowInts(Vec<i64>),
}

impl Node {
    /// Converts decoded JSON the way Go's `map[string]any` is encoded: object
    /// keys sorted with yaml.v3's natural order, every number a float64.
    pub fn from_json(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Number(n) => Self::Float(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => Self::Str(s.clone()),
            Value::Array(items) => Self::Seq(items.iter().map(Self::from_json).collect()),
            Value::Object(map) => {
                let mut entries: Vec<(String, Node)> = map
                    .iter()
                    .map(|(k, v)| (k.clone(), Self::from_json(v)))
                    .collect();
                sort_keys(&mut entries);
                Self::Map(entries)
            }
        }
    }
}

/// Sorts mapping entries with the key order of yaml.v3 (`keyList.Less`).
pub fn sort_keys(entries: &mut [(String, Node)]) {
    entries.sort_by(|a, b| {
        if key_less(&a.0, &b.0) {
            std::cmp::Ordering::Less
        } else if key_less(&b.0, &a.0) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
}

/// Port of yaml.v3 `keyList.Less` for string keys: letters compare by code
/// point, runs of digits compare by numeric value.
fn key_less(a: &str, b: &str) -> bool {
    let ar: Vec<char> = a.chars().collect();
    let br: Vec<char> = b.chars().collect();
    let mut digits = false;
    let mut i = 0;
    while i < ar.len() && i < br.len() {
        if ar[i] == br[i] {
            digits = ar[i].is_ascii_digit();
            i += 1;
            continue;
        }
        let al = ar[i].is_alphabetic();
        let bl = br[i].is_alphabetic();
        if al && bl {
            return ar[i] < br[i];
        }
        if al || bl {
            if digits {
                return al;
            }
            return bl;
        }
        let mut an: i64 = 0;
        let mut bn: i64 = 0;
        if ar[i] == '0' || br[i] == '0' {
            let mut j = i;
            while j > 0 && ar[j - 1].is_ascii_digit() {
                j -= 1;
                if ar[j] != '0' {
                    an = 1;
                    bn = 1;
                    break;
                }
            }
        }
        let mut ai = i;
        while ai < ar.len() && ar[ai].is_ascii_digit() {
            an = an
                .wrapping_mul(10)
                .wrapping_add(i64::from(ar[ai] as u8 - b'0'));
            ai += 1;
        }
        let mut bi = i;
        while bi < br.len() && br[bi].is_ascii_digit() {
            bn = bn
                .wrapping_mul(10)
                .wrapping_add(i64::from(br[bi] as u8 - b'0'));
            bi += 1;
        }
        if an != bn {
            return an < bn;
        }
        if ai != bi {
            return ai < bi;
        }
        return ar[i] < br[i];
    }
    ar.len() < br.len()
}

/// Formats a float like Go's `strconv.FormatFloat(f, 'g', -1, 64)`, with the
/// yaml.v3 spellings of the special values.
pub fn format_float(f: f64) -> String {
    if f.is_nan() {
        return ".nan".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 { ".inf" } else { "-.inf" }.to_owned();
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    // `{:e}` yields the shortest round-trip digits: "d.ddde<exp>".
    let sci = format!("{f:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let (neg, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mantissa),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let sign = if neg { "-" } else { "" };
    // Go: shortest formatting switches to %e when exp < -4 || exp >= 21 for
    // `%v`, but strconv's 'g' uses eprec = 6 when the precision is shortest.
    let eprec = 6;
    if exp < -4 || exp >= eprec {
        let mut out = String::from(sign);
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exp.unsigned_abs()));
        return out;
    }
    let mut out = String::from(sign);
    let point = exp + 1; // digits before the decimal point
    if point <= 0 {
        out.push_str("0.");
        for _ in 0..(-point) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let point = point as usize;
        if digits.len() <= point {
            out.push_str(&digits);
            for _ in 0..(point - digits.len()) {
                out.push('0');
            }
        } else {
            out.push_str(&digits[..point]);
            out.push('.');
            out.push_str(&digits[point..]);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Scalar resolution: does a plain string read back as something else?
// ---------------------------------------------------------------------------

/// True when `s`, written unquoted, would not read back as a string
/// (yaml.v3 `resolve` plus `isBase60Float` and `isOldBool`).
fn needs_quotes(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if is_old_bool(s) || is_base60_float(s) {
        return true;
    }
    resolves_to_non_string(s)
}

fn is_old_bool(s: &str) -> bool {
    matches!(
        s,
        "y" | "Y"
            | "yes"
            | "Yes"
            | "YES"
            | "on"
            | "On"
            | "ON"
            | "n"
            | "N"
            | "no"
            | "No"
            | "NO"
            | "off"
            | "Off"
            | "OFF"
    )
}

/// `^[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+(?:\.[0-9_]*)?$`
fn is_base60_float(s: &str) -> bool {
    if !s.contains(':') {
        return false;
    }
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    if i >= b.len() || !b[i].is_ascii_digit() {
        return false;
    }
    i += 1;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
        i += 1;
    }
    let mut groups = 0;
    while i < b.len() && b[i] == b':' {
        i += 1;
        // [0-5]?[0-9]
        if i < b.len()
            && (b'0'..=b'5').contains(&b[i])
            && i + 1 < b.len()
            && b[i + 1].is_ascii_digit()
        {
            i += 2;
        } else if i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        } else {
            return false;
        }
        groups += 1;
    }
    if groups == 0 {
        return false;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1;
        }
    }
    i == b.len()
}

fn resolves_to_non_string(s: &str) -> bool {
    let first = s.as_bytes()[0];
    // resolveTable: hints exist only for these first bytes.
    match first {
        b'+'
        | b'-'
        | b'0'..=b'9'
        | b'.'
        | b'y'
        | b'Y'
        | b'n'
        | b'N'
        | b't'
        | b'T'
        | b'f'
        | b'F'
        | b'o'
        | b'O'
        | b'~' => {}
        _ => return false,
    }
    if matches!(
        s,
        "~" | "null"
            | "Null"
            | "NULL"
            | "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | ".nan"
            | ".NaN"
            | ".NAN"
            | ".inf"
            | ".Inf"
            | ".INF"
            | "+.inf"
            | "+.Inf"
            | "+.INF"
            | "-.inf"
            | "-.Inf"
            | "-.INF"
    ) {
        return true;
    }
    match first {
        b'.' => s.parse::<f64>().is_ok() && s.bytes().all(|c| c != b'_'),
        b'0'..=b'9' | b'+' | b'-' => {
            if is_timestamp(s) {
                return true;
            }
            let plain: String = s.chars().filter(|c| *c != '_').collect();
            if parse_int_base0(&plain) || is_yaml_float(&plain) {
                return true;
            }
            for (prefix, radix) in [("0b", 2), ("-0b", 2), ("0o", 8), ("-0o", 8)] {
                if let Some(rest) = plain.strip_prefix(prefix)
                    && i64::from_str_radix(rest, radix).is_ok()
                {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

/// `strconv.ParseInt(s, 0, 64)` or `ParseUint(s, 0, 64)` succeeds.
fn parse_int_base0(s: &str) -> bool {
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if rest.is_empty() {
        return false;
    }
    let (radix, digits) =
        if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            (16, r)
        } else if let Some(r) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
            (2, r)
        } else if let Some(r) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
            (8, r)
        } else if rest.len() > 1 && rest.starts_with('0') {
            (8, &rest[1..])
        } else {
            (10, rest)
        };
    if digits.is_empty() {
        return false;
    }
    match u128::from_str_radix(digits, radix) {
        Ok(v) => {
            if neg {
                v <= (1u128 << 63)
            } else {
                v <= u128::from(u64::MAX)
            }
        }
        Err(_) => false,
    }
}

/// `^[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?$`
fn is_yaml_float(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return false;
        }
    } else {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return false;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    i == b.len() && s.parse::<f64>().is_ok_and(f64::is_finite)
}

/// yaml.v3 `parseTimestamp`: four digits, a dash, then one of the allowed
/// layouts with a valid calendar date and time.
fn is_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i != 4 || i == b.len() || b[i] != b'-' {
        return false;
    }
    let year: u32 = s[..4].parse().unwrap_or(0);
    let rest = &s[5..];
    // month "-" day then optionally a time.
    let (month, rest) = take_num(rest, 2);
    let Some(rest) = rest.strip_prefix('-') else {
        return false;
    };
    let (day, rest) = take_num(rest, 2);
    let (Some(month), Some(day)) = (month, day) else {
        return false;
    };
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return false;
    }
    if rest.is_empty() {
        return true;
    }
    let rest = match rest.as_bytes()[0] {
        b'T' | b't' | b' ' => &rest[1..],
        _ => return false,
    };
    let (hour, rest) = take_num(rest, 2);
    let Some(rest) = rest.strip_prefix(':') else {
        return false;
    };
    let (minute, rest) = take_num(rest, 2);
    let Some(rest) = rest.strip_prefix(':') else {
        return false;
    };
    let (second, mut rest) = take_num(rest, 2);
    match (hour, minute, second) {
        (Some(h), Some(m), Some(sec)) if h < 24 && m < 60 && sec < 60 => {}
        _ => return false,
    }
    if let Some(frac) = rest.strip_prefix('.') {
        let n = frac.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return false;
        }
        rest = &frac[n..];
    }
    if rest.is_empty() {
        return true;
    }
    // Zone: Z, or +hh:mm / -hh:mm (the "Z07:00" layout), optionally after a
    // space for the "2006-1-2 15:4:5.999999999" layout (not allowed).
    if rest == "Z" {
        return true;
    }
    let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') else {
        return false;
    };
    let zone = &rest[sign.len_utf8()..];
    let (zh, zr) = take_num(zone, 2);
    let Some(zr) = zr.strip_prefix(':') else {
        return false;
    };
    let (zm, zr) = take_num(zr, 2);
    zr.is_empty() && matches!((zh, zm), (Some(h), Some(m)) if h < 24 && m < 60)
}

/// Takes one or two leading digits.
fn take_num(s: &str, max: usize) -> (Option<u32>, &str) {
    let n = s.bytes().take(max).take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return (None, s);
    }
    (s[..n].parse().ok(), &s[n..])
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) {
                29
            } else {
                28
            }
        }
    }
}

// ---------------------------------------------------------------------------
// libyaml scalar analysis and style selection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    SingleQuoted,
    DoubleQuoted,
    Literal,
}

struct Analysis {
    multiline: bool,
    flow_plain_allowed: bool,
    block_plain_allowed: bool,
    single_quoted_allowed: bool,
    block_allowed: bool,
}

fn is_break(c: char) -> bool {
    matches!(c, '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// libyaml `is_printable` (tab is handled apart): DEL, C1 controls, U+FEFF, U+FFFE, U+FFFF and
/// everything outside the BMP are special characters.
fn is_printable(c: char) -> bool {
    let u = u32::from(c);
    u == 0x0A
        || (0x20..=0x7E).contains(&u)
        || (0xA0..=0xD7FF).contains(&u)
        || ((0xE000..=0xFFFD).contains(&u) && u != 0xFEFF)
}

fn analyze(value: &str) -> Analysis {
    if value.is_empty() {
        return Analysis {
            multiline: false,
            flow_plain_allowed: false,
            block_plain_allowed: true,
            single_quoted_allowed: true,
            block_allowed: false,
        };
    }
    let chars: Vec<char> = value.chars().collect();
    let mut block_indicators = false;
    let mut flow_indicators = false;
    let mut line_breaks = false;
    let mut special_characters = false;
    let mut tab_characters = false;
    let mut leading_space = false;
    let mut leading_break = false;
    let mut trailing_space = false;
    let mut trailing_break = false;
    let mut break_space = false;
    let mut space_break = false;
    let mut previous_space = false;
    let mut previous_break = false;

    if value.starts_with("---") || value.starts_with("...") {
        block_indicators = true;
        flow_indicators = true;
    }

    let mut preceded_by_whitespace = true;
    for (i, &c) in chars.iter().enumerate() {
        let followed_by_whitespace = i + 1 >= chars.len() || matches!(chars[i + 1], ' ' | '\t');
        if i == 0 {
            match c {
                '#' | ',' | '[' | ']' | '{' | '}' | '&' | '*' | '!' | '|' | '>' | '\'' | '"'
                | '%' | '@' | '`' => {
                    flow_indicators = true;
                    block_indicators = true;
                }
                '?' | ':' => {
                    flow_indicators = true;
                    if followed_by_whitespace {
                        block_indicators = true;
                    }
                }
                '-' if followed_by_whitespace => {
                    flow_indicators = true;
                    block_indicators = true;
                }
                _ => {}
            }
        } else {
            match c {
                ',' | '?' | '[' | ']' | '{' | '}' => flow_indicators = true,
                ':' => {
                    flow_indicators = true;
                    if followed_by_whitespace {
                        block_indicators = true;
                    }
                }
                '#' if preceded_by_whitespace => {
                    flow_indicators = true;
                    block_indicators = true;
                }
                _ => {}
            }
        }
        if c == '\t' {
            tab_characters = true;
        } else if !is_printable(c) {
            special_characters = true;
        }
        if c == ' ' {
            if i == 0 {
                leading_space = true;
            }
            if i + 1 == chars.len() {
                trailing_space = true;
            }
            if previous_break {
                break_space = true;
            }
            previous_space = true;
            previous_break = false;
        } else if is_break(c) {
            line_breaks = true;
            if i == 0 {
                leading_break = true;
            }
            if i + 1 == chars.len() {
                trailing_break = true;
            }
            if previous_space {
                space_break = true;
            }
            previous_space = false;
            previous_break = true;
        } else {
            previous_space = false;
            previous_break = false;
        }
        preceded_by_whitespace = matches!(c, ' ' | '\t') || is_break(c);
    }

    let mut a = Analysis {
        multiline: line_breaks,
        flow_plain_allowed: true,
        block_plain_allowed: true,
        single_quoted_allowed: true,
        block_allowed: true,
    };
    if leading_space || leading_break || trailing_space || trailing_break {
        a.flow_plain_allowed = false;
        a.block_plain_allowed = false;
    }
    if trailing_space {
        a.block_allowed = false;
    }
    if break_space {
        a.flow_plain_allowed = false;
        a.block_plain_allowed = false;
        a.single_quoted_allowed = false;
    }
    if space_break || tab_characters || special_characters {
        a.flow_plain_allowed = false;
        a.block_plain_allowed = false;
        a.single_quoted_allowed = false;
    }
    if space_break || special_characters {
        a.block_allowed = false;
    }
    if line_breaks {
        a.flow_plain_allowed = false;
        a.block_plain_allowed = false;
    }
    if flow_indicators {
        a.flow_plain_allowed = false;
    }
    if block_indicators {
        a.block_plain_allowed = false;
    }
    a
}

/// The style yaml.v3 asks for (`stringv`), after libyaml's downgrades
/// (`yaml_emitter_select_scalar_style`) in block context.
fn choose_style(value: &str, simple_key: bool) -> Style {
    let requested = if value.contains('\n') {
        Style::Literal
    } else if needs_quotes(value) {
        Style::DoubleQuoted
    } else {
        Style::Plain
    };
    let a = analyze(value);
    let mut style = requested;
    if simple_key && a.multiline {
        style = Style::DoubleQuoted;
    }
    if style == Style::Plain {
        if !a.block_plain_allowed {
            style = Style::SingleQuoted;
        }
        if value.is_empty() && simple_key {
            style = Style::SingleQuoted;
        }
    }
    if style == Style::SingleQuoted && !a.single_quoted_allowed {
        style = Style::DoubleQuoted;
    }
    if style == Style::Literal && (!a.block_allowed || simple_key) {
        style = Style::DoubleQuoted;
    }
    style
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

struct Writer {
    out: String,
}

impl Writer {
    fn spaces(&mut self, n: usize) {
        for _ in 0..n {
            self.out.push(' ');
        }
    }

    /// Writes a scalar after a key's colon, a sequence dash or at the start
    /// of a document. `content_indent` is the indent of continuation lines.
    fn scalar(&mut self, value: &str, content_indent: usize, simple_key: bool) {
        match choose_style(value, simple_key) {
            Style::Plain => self.plain(value),
            Style::SingleQuoted => self.single_quoted(value, content_indent),
            Style::DoubleQuoted => self.double_quoted(value),
            Style::Literal => self.literal(value, content_indent),
        }
    }

    fn plain(&mut self, value: &str) {
        self.out.push_str(value);
    }

    /// libyaml `write_single_quoted_scalar`. Only a line separator such as
    /// U+2028 gets here with a break in it (a value with `\n` is a literal
    /// or double-quoted); it is written as is and the next line is indented.
    fn single_quoted(&mut self, value: &str, indent: usize) {
        self.out.push('\'');
        let mut breaks = false;
        for c in value.chars() {
            if c != ' ' && is_break(c) {
                if !breaks && c == '\n' {
                    self.out.push('\n');
                }
                self.out.push(c);
                breaks = true;
            } else {
                if breaks {
                    self.spaces(indent);
                }
                if c == '\'' {
                    self.out.push('\'');
                }
                self.out.push(c);
                breaks = false;
            }
        }
        if breaks {
            self.spaces(indent);
        }
        self.out.push('\'');
    }

    fn double_quoted(&mut self, value: &str) {
        self.out.push('"');
        for c in value.chars() {
            if !is_printable(c)
                || c == '\t'
                || c == '\u{FEFF}'
                || is_break(c)
                || c == '"'
                || c == '\\'
            {
                self.out.push('\\');
                match c {
                    '\0' => self.out.push('0'),
                    '\u{07}' => self.out.push('a'),
                    '\u{08}' => self.out.push('b'),
                    '\t' => self.out.push('t'),
                    '\n' => self.out.push('n'),
                    '\u{0B}' => self.out.push('v'),
                    '\u{0C}' => self.out.push('f'),
                    '\r' => self.out.push('r'),
                    '\u{1B}' => self.out.push('e'),
                    '"' => self.out.push('"'),
                    '\\' => self.out.push('\\'),
                    '\u{85}' => self.out.push('N'),
                    '\u{A0}' => self.out.push('_'),
                    '\u{2028}' => self.out.push('L'),
                    '\u{2029}' => self.out.push('P'),
                    _ => {
                        let u = u32::from(c);
                        if u <= 0xFF {
                            self.out.push_str(&format!("x{u:02X}"));
                        } else if u <= 0xFFFF {
                            self.out.push_str(&format!("u{u:04X}"));
                        } else {
                            self.out.push_str(&format!("U{u:08X}"));
                        }
                    }
                }
            } else {
                self.out.push(c);
            }
        }
        self.out.push('"');
    }

    /// libyaml `write_literal_scalar`. The line break that ends the header
    /// is written lazily, by the first line of text or by the first break of
    /// the value, so a value that starts with a break loses it, exactly as
    /// in yaml.v3 (the Go output is the reference).
    fn literal(&mut self, value: &str, indent: usize) {
        self.out.push('|');
        let chars: Vec<char> = value.chars().collect();
        if chars.first().is_some_and(|c| *c == ' ' || is_break(*c)) {
            self.out.push_str(&INDENT.to_string());
        }
        match chars.last() {
            None => self.out.push('-'),
            Some(last) if !is_break(*last) => self.out.push('-'),
            Some(_) => {
                let n = chars.len();
                if n == 1 || is_break(chars[n - 2]) {
                    self.out.push('+');
                }
            }
        }
        let mut breaks = true;
        let mut at_line_start = false;
        for &c in &chars {
            if is_break(c) {
                self.out.push(if c == '\r' { '\r' } else { '\n' });
                at_line_start = true;
                breaks = true;
            } else {
                if breaks {
                    if !at_line_start {
                        self.out.push('\n');
                    }
                    self.spaces(indent);
                }
                self.out.push(c);
                at_line_start = false;
                breaks = false;
            }
        }
    }

    /// Ends the current line (unless a literal scalar already did) and
    /// indents the next one.
    fn newline_indent(&mut self, indent: usize) {
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.spaces(indent);
    }

    /// A mapping key. libyaml writes a key as `key:` only when it is a
    /// single line of at most 128 bytes; otherwise it uses the complex form
    /// `? key` on one line and `: value` on the next.
    fn key(&mut self, key: &str, indent: usize) {
        let simple = key.len() <= 128 && !key.chars().any(is_break);
        if simple {
            self.scalar(key, 0, true);
            self.out.push(':');
        } else {
            self.out.push_str("? ");
            self.scalar(key, indent + INDENT, false);
            self.newline_indent(indent);
            self.out.push(':');
        }
    }

    fn mapping(&mut self, entries: &[(String, Node)], indent: usize, first_inline: bool) {
        for (n, (key, value)) in entries.iter().enumerate() {
            if n > 0 || !first_inline {
                self.newline_indent(indent);
            }
            self.key(key, indent);
            self.value(value, indent);
        }
    }

    fn sequence(&mut self, items: &[Node], indent: usize, first_inline: bool) {
        for (n, item) in items.iter().enumerate() {
            if n > 0 || !first_inline {
                self.newline_indent(indent);
            }
            self.out.push('-');
            match item {
                Node::Map(entries) if !entries.is_empty() => {
                    self.out.push(' ');
                    self.mapping(entries, indent + INDENT, true);
                }
                Node::Seq(inner) if !inner.is_empty() => {
                    self.out.push(' ');
                    self.sequence(inner, indent + INDENT, true);
                }
                other => self.inline_value(other, indent + INDENT),
            }
        }
    }

    /// Value after `key:` of a mapping whose keys sit at `indent`.
    fn value(&mut self, value: &Node, indent: usize) {
        match value {
            Node::Map(entries) if !entries.is_empty() => {
                self.mapping(entries, indent + INDENT, false);
            }
            Node::Seq(items) if !items.is_empty() => {
                self.sequence(items, indent + INDENT, false);
            }
            other => self.inline_value(other, indent + INDENT),
        }
    }

    /// A value written on the same line as its key or dash.
    fn inline_value(&mut self, value: &Node, content_indent: usize) {
        self.out.push(' ');
        match value {
            Node::Null => self.out.push_str("null"),
            Node::Bool(b) => self.out.push_str(if *b { "true" } else { "false" }),
            Node::Float(f) => self.out.push_str(&format_float(*f)),
            Node::Int(i) => self.out.push_str(&i.to_string()),
            Node::Str(s) => self.scalar(s, content_indent, false),
            Node::Seq(_) => self.out.push_str("[]"),
            Node::Map(_) => self.out.push_str("{}"),
            Node::FlowInts(items) => {
                self.out.push('[');
                for (n, item) in items.iter().enumerate() {
                    if n > 0 {
                        self.out.push_str(", ");
                    }
                    self.out.push_str(&item.to_string());
                }
                self.out.push(']');
            }
        }
    }
}

/// Serialises a document whose root is a mapping, like
/// `yaml.NewEncoder(buf).Encode(doc)` with `SetIndent(2)`; the result ends
/// with a newline.
pub fn to_string(root: &[(String, Node)]) -> String {
    let mut w = Writer { out: String::new() };
    if root.is_empty() {
        w.out.push_str("{}");
    } else {
        w.mapping(root, 0, true);
    }
    if !w.out.ends_with('\n') {
        w.out.push('\n');
    }
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Node {
        Node::Str(v.to_owned())
    }

    fn doc(entries: Vec<(&str, Node)>) -> String {
        to_string(
            &entries
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn float_formatting_matches_go() {
        let cases = [
            (1.0, "1"),
            (0.0, "0"),
            (-3.0, "-3"),
            (1.5, "1.5"),
            (100000.0, "100000"),
            (1000000.0, "1e+06"),
            (1e21, "1e+21"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (123456.789, "123456.789"),
            (1.0e-7, "1e-07"),
            (2.5e10, "2.5e+10"),
            (f64::INFINITY, ".inf"),
            (f64::NEG_INFINITY, "-.inf"),
        ];
        for (input, want) in cases {
            assert_eq!(format_float(input), want, "{input}");
        }
    }

    #[test]
    fn quoting_follows_yaml_v3() {
        let cases = [
            ("true", "\"true\""),
            ("yes", "\"yes\""),
            ("null", "\"null\""),
            ("123", "\"123\""),
            ("1e3", "\"1e3\""),
            ("0x1F", "\"0x1F\""),
            ("2020-01-01", "\"2020-01-01\""),
            ("~", "\"~\""),
            ("", "\"\""),
            ("#hash", "'#hash'"),
            ("a: b", "'a: b'"),
            (" lead", "' lead'"),
            ("it's", "it's"),
            ("tab\there", "\"tab\\there\""),
            ("héllo ✓", "héllo ✓"),
            ("- dash", "'- dash'"),
            ("plain text", "plain text"),
            ("a\"q", "a\"q"),
        ];
        for (input, want) in cases {
            assert_eq!(
                doc(vec![("k", s(input))]),
                format!("k: {want}\n"),
                "{input:?}"
            );
        }
    }

    #[test]
    fn keys_use_natural_order() {
        let mut entries: Vec<(String, Node)> = ["s10", "s2", "s1", "n", "neg", "y", "big"]
            .iter()
            .map(|k| ((*k).to_owned(), Node::Null))
            .collect();
        sort_keys(&mut entries);
        let order: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(order, ["big", "n", "neg", "s1", "s2", "s10", "y"]);
    }

    #[test]
    fn block_literal_and_nesting() {
        let out = doc(vec![
            ("a", s("line1\nline2")),
            (
                "b",
                Node::Seq(vec![
                    Node::Map(vec![("k".into(), s("v"))]),
                    Node::Seq(vec![]),
                ]),
            ),
            ("c", Node::FlowInts(vec![1, 2])),
        ]);
        assert_eq!(
            out,
            "a: |-\n  line1\n  line2\nb:\n  - k: v\n  - []\nc: [1, 2]\n"
        );
    }
}
