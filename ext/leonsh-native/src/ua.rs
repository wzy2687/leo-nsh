//! A node's user attributes (Leo's uAs, `v.u`) in the two forms Leo's files give them.
//!
//! A `.leo` file writes each one as an attribute of the node's `<t>` element: as it is when its
//! name starts with `str_`, as JSON when it starts with `json_`, and otherwise as the hex of the
//! value pickled by Python (`annotate="7d71002e"` is an empty dict). A `.leojs` file has them
//! as plain JSON, in `uas`. The outline keeps the `.leo` form, and this module goes between the
//! two, so that an outline saved in the other format still has its attributes.
//!
//! Only plain values are read from a pickle: none, booleans, numbers, text, lists, tuples (as
//! lists, which is what Leo's own `.leojs` writer makes of them) and dicts with text keys.
//! Anything else stays as the hex it was, under `KEPT_KEY`, and comes back from there.

use serde_json::{Map, Number, Value};
use std::collections::{BTreeMap, HashMap};

/// Where `.leojs` keeps the attributes that are not plain values: name -> the hex of the `.leo` file.
pub const KEPT_KEY: &str = "leonsh_pickled";

/// The `uas` entry of a node: its attributes as JSON. `None` when it has none.
pub fn to_json(attrs: &BTreeMap<String, String>) -> Option<Value> {
    let mut plain = Map::new();
    let mut kept = Map::new();
    for (key, text) in attrs {
        match attr_to_json(key, text) {
            Some(value) => {
                plain.insert(key.clone(), value);
            }
            None => {
                kept.insert(key.clone(), Value::String(text.clone()));
            }
        }
    }
    if !kept.is_empty() {
        plain.insert(KEPT_KEY.to_string(), Value::Object(kept));
    }
    (!plain.is_empty()).then_some(Value::Object(plain))
}

/// The attributes of a node from its `uas` entry, each in the form a `.leo` file writes.
pub fn from_json(entry: &Value) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    let Value::Object(map) = entry else {
        return attrs;
    };
    for (key, value) in map {
        if key == KEPT_KEY {
            if let Value::Object(kept) = value {
                for (k, v) in kept {
                    if let (true, Value::String(text)) = (is_attr_name(k), v) {
                        attrs.insert(k.clone(), text.clone());
                    }
                }
                continue;
            }
        }
        // An XML attribute needs a name: what cannot be one is not taken (Leo's `.leo` writer
        // would make a file that cannot be read of it).
        if is_attr_name(key) {
            attrs.insert(key.clone(), attr_from_json(key, value));
        }
    }
    attrs
}

fn is_attr_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !matches!(name, "tx" | "t" | "a")
}

fn attr_to_json(key: &str, text: &str) -> Option<Value> {
    if key.starts_with("str_") {
        return Some(Value::String(text.to_string()));
    }
    if key.starts_with("json_") {
        if let Ok(value) = serde_json::from_str(text) {
            return Some(value);
        }
    }
    unpickle(&unhex(text)?)
}

fn attr_from_json(key: &str, value: &Value) -> String {
    if key.starts_with("str_") {
        if let Value::String(text) = value {
            return text.clone();
        }
    }
    if key.starts_with("json_") {
        // As Leo writes it: no blanks, keys in order (serde_json keeps a map sorted).
        if let Ok(text) = serde_json::to_string(value) {
            return text;
        }
    }
    hex(&pickle(value))
}

/// The plain value of an attribute that is the hex of a pickle. `None` when it is not one.
pub fn unpickle_hex(text: &str) -> Option<Value> {
    unpickle(&unhex(text)?)
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    bytes.chunks(2).map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?)).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The hex of the value's pickle: the form of an attribute in a `.leo` file.
pub fn pickle_hex(value: &Value) -> String {
    hex(&pickle(value))
}

/// The value as Python's `pickle.dumps(value, protocol=1)` writes it (Leo's `fc.pickle`).
pub fn pickle(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    let mut memo = 0u32;
    put(value, &mut out, &mut memo);
    out.push(b'.');
    out
}

fn put_memo(out: &mut Vec<u8>, memo: &mut u32) {
    if *memo < 256 {
        out.extend([b'q', *memo as u8]);
    } else {
        out.push(b'r');
        out.extend(memo.to_le_bytes());
    }
    *memo += 1;
}

fn put_text(text: &str, out: &mut Vec<u8>, memo: &mut u32) {
    out.push(b'X');
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
    put_memo(out, memo);
}

fn put(value: &Value, out: &mut Vec<u8>, memo: &mut u32) {
    match value {
        Value::Null => out.push(b'N'),
        Value::Bool(b) => out.extend(if *b { b"I01\n" } else { b"I00\n" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if (0..256).contains(&i) {
                    out.extend([b'K', i as u8]);
                } else if (0..65536).contains(&i) {
                    out.push(b'M');
                    out.extend((i as u16).to_le_bytes());
                } else if let Ok(small) = i32::try_from(i) {
                    out.push(b'J');
                    out.extend(small.to_le_bytes());
                } else {
                    out.extend(format!("L{i}L\n").as_bytes());
                }
            } else if let Some(u) = n.as_u64() {
                out.extend(format!("L{u}L\n").as_bytes());
            } else {
                out.push(b'G');
                out.extend(n.as_f64().unwrap_or(0.0).to_be_bytes());
            }
        }
        Value::String(text) => put_text(text, out, memo),
        Value::Array(items) => {
            out.push(b']');
            put_memo(out, memo);
            for batch in items.chunks(1000) {
                if let [one] = batch {
                    put(one, out, memo);
                    out.push(b'a');
                } else {
                    out.push(b'(');
                    for item in batch {
                        put(item, out, memo);
                    }
                    out.push(b'e');
                }
            }
        }
        Value::Object(map) => {
            out.push(b'}');
            put_memo(out, memo);
            let entries: Vec<(&String, &Value)> = map.iter().collect();
            for batch in entries.chunks(1000) {
                let many = batch.len() > 1;
                if many {
                    out.push(b'(');
                }
                for (key, item) in batch {
                    put_text(key, out, memo);
                    put(item, out, memo);
                }
                out.push(if many { b'u' } else { b's' });
            }
        }
    }
}

/// What is on the unpickler's stack: a value (`None` is a mark), and where in the memo it is.
struct Slot {
    val: Option<Value>,
    memo: Option<u32>,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let part = self.data.get(self.at..end)?;
        self.at = end;
        Some(part)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn raw_line(&mut self) -> Option<&'a [u8]> {
        let rest = self.data.get(self.at..)?;
        let end = rest.iter().position(|&b| b == b'\n')?;
        self.at += end + 1;
        Some(&rest[..end])
    }
    fn line(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.raw_line()?).ok()
    }
    fn text(&mut self, n: usize) -> Option<Value> {
        Some(Value::String(std::str::from_utf8(self.take(n)?).ok()?.to_string()))
    }
}

/// The unpickler's stack and memo. A list or dict is put in the memo while it is empty and
/// filled afterwards, so the memo's copy follows each change of the one on the stack.
#[derive(Default)]
struct Machine {
    stack: Vec<Slot>,
    memo: HashMap<u32, Value>,
    /// The lists and dicts that were taken from the memo while they were still on the stack.
    taken_early: Vec<u32>,
}

impl Machine {
    fn push(&mut self, value: Value) {
        self.stack.push(Slot { val: Some(value), memo: None });
    }
    fn pop(&mut self) -> Option<Value> {
        self.stack.pop()?.val
    }
    /// The values above the last mark, which is taken off too.
    fn pop_mark(&mut self) -> Option<Vec<Value>> {
        let at = self.stack.iter().rposition(|s| s.val.is_none())?;
        let items = self.stack.split_off(at + 1);
        self.stack.pop();
        items.into_iter().map(|s| s.val).collect()
    }
    fn put(&mut self, at: u32) -> Option<()> {
        let top = self.stack.last_mut()?;
        top.memo = Some(at);
        self.memo.insert(at, top.val.clone()?);
        Some(())
    }
    fn get(&mut self, at: u32) -> Option<()> {
        // A list on the stack that is taken from the memo is either done and waits to go into
        // another (which is fine: it is there twice), or it is being put into itself, which is
        // no plain value. The second shows when it changes afterwards: see `still_open`.
        if self.stack.iter().any(|s| s.memo == Some(at) && !matches!(s.val, Some(Value::String(_)))) {
            self.taken_early.push(at);
        }
        let value = self.memo.get(&at)?.clone();
        self.push(value);
        Some(())
    }
    /// The list or dict on top was changed: its place in the memo has it as it is now.
    fn changed(&mut self) {
        if let Some(Slot { val: Some(value), memo: Some(at) }) = self.stack.last() {
            self.memo.insert(*at, value.clone());
        }
    }
    /// True when the list or dict on top was taken from the memo before this change of it:
    /// the copy that was taken does not have the change, so the value cannot be had.
    fn still_open(&self) -> bool {
        self.stack.last().and_then(|s| s.memo).is_some_and(|at| self.taken_early.contains(&at))
    }
    fn append(&mut self, items: Vec<Value>) -> Option<()> {
        if self.still_open() {
            return None;
        }
        let Some(Slot { val: Some(Value::Array(list)), .. }) = self.stack.last_mut() else {
            return None;
        };
        list.extend(items);
        self.changed();
        Some(())
    }
    fn set_items(&mut self, items: Vec<Value>) -> Option<()> {
        if items.len() % 2 != 0 || self.still_open() {
            return None;
        }
        let Some(Slot { val: Some(Value::Object(map)), .. }) = self.stack.last_mut() else {
            return None;
        };
        let mut items = items.into_iter();
        while let (Some(key), Some(value)) = (items.next(), items.next()) {
            // JSON has text keys only.
            let Value::String(key) = key else {
                return None;
            };
            map.insert(key, value);
        }
        self.changed();
        Some(())
    }
}

fn float(f: f64) -> Option<Value> {
    Number::from_f64(f).map(Value::Number)
}

fn long(bytes: &[u8]) -> Option<Value> {
    if bytes.len() > 8 {
        return None;
    }
    let negative = bytes.last().is_some_and(|b| b & 0x80 != 0);
    let mut all = [if negative { 0xff } else { 0u8 }; 8];
    all[..bytes.len()].copy_from_slice(bytes);
    Some(Value::from(i64::from_le_bytes(all)))
}

/// Text of protocol 0 (`V`): Python's raw-unicode-escape.
fn raw_unicode(line: &[u8]) -> Option<String> {
    let mut out = String::new();
    let mut i = 0;
    while i < line.len() {
        let width = match line.get(i..i + 2) {
            Some(b"\\u") => 4,
            Some(b"\\U") => 8,
            _ => 0,
        };
        if width > 0 {
            let digits = std::str::from_utf8(line.get(i + 2..i + 2 + width)?).ok()?;
            out.push(char::from_u32(u32::from_str_radix(digits, 16).ok()?)?);
            i += 2 + width;
        } else {
            out.push(line[i] as char);
            i += 1;
        }
    }
    Some(out)
}

/// The plain value a pickle holds. `None` for anything else: a pickle that is cut short, that
/// builds an object of some class, bytes, a set, a number JSON has no place for.
pub fn unpickle(data: &[u8]) -> Option<Value> {
    let mut r = Reader { data, at: 0 };
    let mut m = Machine::default();
    loop {
        let op = r.byte()?;
        match op {
            b'.' => {
                let value = m.pop()?;
                return (m.stack.is_empty() && r.at == data.len()).then_some(value);
            }
            0x80 => {
                r.byte()?;
            }
            0x95 => {
                r.take(8)?;
            }
            b'N' => m.push(Value::Null),
            0x88 => m.push(Value::Bool(true)),
            0x89 => m.push(Value::Bool(false)),
            b'I' => {
                let line = r.line()?;
                m.push(match line {
                    "01" => Value::Bool(true),
                    "00" => Value::Bool(false),
                    _ => Value::from(line.trim().parse::<i64>().ok()?),
                });
            }
            b'K' => m.push(Value::from(r.byte()?)),
            b'M' => m.push(Value::from(u16::from_le_bytes(r.take(2)?.try_into().ok()?))),
            b'J' => m.push(Value::from(i32::from_le_bytes(r.take(4)?.try_into().ok()?))),
            b'L' => {
                let line = r.line()?;
                m.push(Value::from(line.trim().trim_end_matches('L').parse::<i64>().ok()?));
            }
            0x8a => {
                let n = r.byte()? as usize;
                m.push(long(r.take(n)?)?);
            }
            b'F' => m.push(float(r.line()?.trim().parse().ok()?)?),
            b'G' => m.push(float(f64::from_be_bytes(r.take(8)?.try_into().ok()?))?),
            b'X' | b'T' => {
                let n = r.u32()? as usize;
                m.push(r.text(n)?);
            }
            0x8c | b'U' => {
                let n = r.byte()? as usize;
                m.push(r.text(n)?);
            }
            0x8d => {
                let n = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
                m.push(r.text(usize::try_from(n).ok()?)?);
            }
            b'V' => m.push(Value::String(raw_unicode(r.raw_line()?)?)),
            // A tuple is read as a list: that is what Leo's own .leojs writer makes of it.
            b']' | b')' => m.push(Value::Array(Vec::new())),
            b'}' => m.push(Value::Object(Map::new())),
            b'(' => m.stack.push(Slot { val: None, memo: None }),
            b'l' | b't' => {
                let items = m.pop_mark()?;
                m.push(Value::Array(items));
            }
            0x85..=0x87 => {
                let mut items = Vec::new();
                for _ in 0..(op - 0x84) {
                    items.push(m.pop()?);
                }
                items.reverse();
                m.push(Value::Array(items));
            }
            b'd' => {
                let items = m.pop_mark()?;
                m.push(Value::Object(Map::new()));
                m.set_items(items)?;
            }
            b'a' => {
                let item = m.pop()?;
                m.append(vec![item])?;
            }
            b'e' => {
                let items = m.pop_mark()?;
                m.append(items)?;
            }
            b's' => {
                let value = m.pop()?;
                let key = m.pop()?;
                m.set_items(vec![key, value])?;
            }
            b'u' => {
                let items = m.pop_mark()?;
                m.set_items(items)?;
            }
            b'q' => {
                let at = r.byte()? as u32;
                m.put(at)?;
            }
            b'r' => {
                let at = r.u32()?;
                m.put(at)?;
            }
            b'p' => {
                let at = r.line()?.trim().parse().ok()?;
                m.put(at)?;
            }
            0x94 => {
                let at = m.memo.len() as u32;
                m.put(at)?;
            }
            b'h' => {
                let at = r.byte()? as u32;
                m.get(at)?;
            }
            b'j' => {
                let at = r.u32()?;
                m.get(at)?;
            }
            b'g' => {
                let at = r.line()?.trim().parse().ok()?;
                m.get(at)?;
            }
            b'0' => {
                m.stack.pop()?;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A_SET: &str = "635f5f6275696c74696e5f5f0a7365740a7100285d71014b01617471025271032e";

    #[test]
    fn reads_what_python_pickles() {
        // pickle.dumps(value, protocol=1).hex(), from Python 3.
        for (hex_text, value) in [
            ("7d71002e", json!({})),
            ("4e2e", json!(null)),
            ("4930310a2e", json!(true)),
            ("4b052e", json!(5)),
            ("4de8032e", json!(1000)),
            ("4a000001002e", json!(65536)),
            ("4afeffffff2e", json!(-2)),
            ("473ff80000000000002e", json!(1.5)),
            ("5802000000686971002e", json!("hi")),
            ("5d71002858010000006171014b014e652e", json!(["a", 1, null])),
            ("7d71002858010000006171015d71022858010000007871036803655801000000627104473fe0000000000000752e", json!({"a": ["x", "x"], "b": 0.5})),
            ("4c313039393531313632373737364c0a2e", json!(1099511627776i64)),
        ] {
            assert_eq!(unpickle(&unhex(hex_text).unwrap()), Some(value.clone()), "{hex_text}");
            // And what is written is read back as it was.
            assert_eq!(unpickle(&pickle(&value)), Some(value));
        }
        // What is written is what Python writes, where there is nothing to share.
        for (hex_text, value) in [
            ("7d71002e", json!({})),
            ("4930310a2e", json!(true)),
            ("4a000001002e", json!(65536)),
            ("5d71002858010000006171014b014e652e", json!(["a", 1, null])),
            ("4c313039393531313632373737364c0a2e", json!(1099511627776i64)),
        ] {
            assert_eq!(hex(&pickle(&value)), hex_text);
        }
        // Protocols 2 and 4, a tuple, a large number, and one list that is there twice.
        assert_eq!(unpickle(&unhex("80027d71005803000000e4bda071014b01732e").unwrap()), Some(json!({"你": 1})));
        assert_eq!(unpickle(&unhex("80049510000000000000007d948c0161945d94284b014b0265732e").unwrap()), Some(json!({"a": [1, 2]})));
        assert_eq!(unpickle(&unhex("8004950e000000000000007d948c0161944b014b028694732e").unwrap()), Some(json!({"a": [1, 2]})));
        assert_eq!(unpickle(&unhex("80028a060000000000012e").unwrap()), Some(json!(1099511627776i64)));
        assert_eq!(unpickle(&unhex("5d7100285d71015801000000737102616801652e").unwrap()), Some(json!([["s"], ["s"]])));
    }

    #[test]
    fn what_is_not_a_plain_value_is_kept_as_it_is() {
        // A set and bytes (a class is called), a dict with a number as key, a pickle cut short,
        // a list that holds itself, something after the end.
        let bytes = "635f636f646563730a656e636f64650a71002858020000006869710158060000006c6174696e3171027471035271042e";
        for hex_text in [A_SET, bytes, "7d71004b014b02732e", "5d7100284b01", "5d71006800612e", "5d71005d7101680061612e", "4e2e2e", "zz"] {
            assert_eq!(unhex(hex_text).and_then(|b| unpickle(&b)), None, "{hex_text}");
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("annotate".to_string(), "7d71002e".to_string());
        attrs.insert("icons".to_string(), A_SET.to_string());
        attrs.insert("str_note".to_string(), "as it is".to_string());
        attrs.insert("json_tags".to_string(), "[\"a\",\"b\"]".to_string());
        let entry = to_json(&attrs).unwrap();
        assert_eq!(entry, json!({
            "annotate": {},
            "str_note": "as it is",
            "json_tags": ["a", "b"],
            KEPT_KEY: {"icons": A_SET},
        }));
        assert_eq!(from_json(&entry), attrs);
        assert_eq!(to_json(&BTreeMap::new()), None);
    }
}
