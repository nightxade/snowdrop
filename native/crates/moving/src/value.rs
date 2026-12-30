//! Values as `WebKit` writes them (`SerializedScriptValue`), as far as the web app uses them:
//! numbers, text, lists, bytes and objects of these. Anything else is refused, and so is a value
//! that does not end where it should.

/// The versions of the format whose lengths have eight bytes and whose end is as read here.
const VERSIONS: std::ops::RangeInclusive<u32> = 15..=15;
const END: u32 = 0xFFFF_FFFF;
/// Text that was in the value before, by its number.
const AGAIN: u32 = 0xFFFF_FFFE;
/// In the length of a text: it has one byte for each character.
const NARROW: u32 = 0x8000_0000;
/// The kind of view that is a `Uint8Array`.
const UINT8: u8 = 2;
/// Deeper than anything the web app keeps.
const DEEPEST: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nothing,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Value>),
    Bytes(Vec<u8>),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader {
            rest: bytes,
            texts: Vec::new(),
        };
        if !VERSIONS.contains(&reader.u32()?) {
            return None;
        }
        let value = reader.value(0)?;
        reader.rest.is_empty().then_some(value)
    }

    fn field(&self, name: &str) -> Option<&Self> {
        let Self::Object(fields) = self else {
            return None;
        };
        let mut fields = fields.iter();
        fields.find_map(|(key, value)| (key == name).then_some(value))
    }

    pub fn text(&self, field: &str) -> Option<&str> {
        match self.field(field)? {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self, field: &str) -> Option<f64> {
        match self.field(field)? {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn bytes(&self, field: &str) -> Option<&[u8]> {
        match self.field(field)? {
            Self::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    texts: Vec<String>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array().map(u8::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn length(&mut self) -> Option<usize> {
        usize::try_from(self.array().map(u64::from_le_bytes)?).ok()
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > DEEPEST {
            return None;
        }
        Some(match self.u8()? {
            1 => self.list(depth)?,
            2 => self.object(depth)?,
            3 | 4 => Value::Nothing,
            5 => Value::Number(self.array().map(i32::from_le_bytes)?.into()),
            6 => Value::Number(0.0),
            7 => Value::Number(1.0),
            8 => Value::Bool(false),
            9 => Value::Bool(true),
            10 => Value::Number(self.array().map(f64::from_le_bytes)?),
            16 => {
                let start = self.u32()?;
                Value::Text(self.string(start)?)
            }
            17 => Value::Text(String::new()),
            22 => self.view()?,
            _ => return None,
        })
    }

    /// `start` is the length of a text, or says that it was there before.
    fn string(&mut self, start: u32) -> Option<String> {
        if start == AGAIN {
            // As small as the numbers were when it was written.
            let which = match self.texts.len() {
                0..=0xFF => self.u8()?.into(),
                0x100..=0xFFFF => self.array().map(u16::from_le_bytes)?.into(),
                _ => usize::try_from(self.u32()?).ok()?,
            };
            return self.texts.get(which).cloned();
        }
        let length = usize::try_from(start & !NARROW).ok()?;
        let text = if start & NARROW == 0 {
            let units = self.take(length.checked_mul(2)?)?;
            let units = units
                .chunks_exact(2)
                .map(|u| u16::from_le_bytes([u[0], u[1]]));
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        } else {
            self.take(length)?.iter().copied().map(char::from).collect()
        };
        self.texts.push(text.clone());
        Some(text)
    }

    fn list(&mut self, depth: usize) -> Option<Value> {
        let length = self.u32()?;
        let mut all = Vec::new();
        for at in 0..length {
            // One with holes is none of ours.
            if self.u32()? != at {
                return None;
            }
            all.push(self.value(depth + 1)?);
        }
        // The end of what has a number, then of what has a name.
        let ends = [self.u32()?, self.u32()?];
        (ends == [END, END]).then_some(Value::List(all))
    }

    fn object(&mut self, depth: usize) -> Option<Value> {
        let mut fields = Vec::new();
        loop {
            let start = self.u32()?;
            if start == END {
                return Some(Value::Object(fields));
            }
            let name = self.string(start)?;
            fields.push((name, self.value(depth + 1)?));
        }
    }

    /// The part of a buffer that is looked at, then the buffer.
    fn view(&mut self) -> Option<Value> {
        let (kind, from, length) = (self.u8()?, self.length()?, self.length()?);
        let is_buffer = self.u8()? == 21;
        if kind != UINT8 || !is_buffer {
            return None;
        }
        let whole = self.length()?;
        let buffer = self.take(whole)?;
        let part = buffer.get(from..from.checked_add(length)?)?;
        Some(Value::Bytes(part.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::Value;

    fn bytes(hex: &str) -> Vec<u8> {
        let hex: Vec<char> = hex.chars().filter(|c| !c.is_whitespace()).collect();
        let pairs = hex.chunks(2).map(|pair| pair.iter().collect::<String>());
        pairs
            .map(|pair| u8::from_str_radix(&pair, 16).expect("hex"))
            .collect()
    }

    /// `{key: 'seq', value: 12}`, as `WebKitGTK` 2.54 wrote it.
    const SMALL: &str = "0f000000 02 03000080 6b6579 10 03000080 736571
        05000080 76616c7565 05 0c000000 ffffffff";

    #[test]
    fn reads_an_object() {
        let value = Value::read(&bytes(SMALL)).expect("a value");
        assert_eq!(value.text("key"), Some("seq"));
        assert_eq!(value.field("value"), Some(&Value::Number(12.0)));
        assert_eq!(value.text("value"), None);
    }

    #[test]
    fn a_text_that_was_there_before_is_found_by_its_number() {
        // {a: 'a', b: 'é你'}
        let value = "0f000000 02 01000080 61 10 feffffff 00
            01000080 62 10 02000000 e900 604f ffffffff";
        let value = Value::read(&bytes(value)).expect("a value");
        assert_eq!(value.text("a"), Some("a"));
        assert_eq!(value.text("b"), Some("é你"));
    }

    #[test]
    fn whatever_is_cut_off_or_goes_on_is_refused() {
        let whole = bytes(SMALL);
        for end in 0..whole.len() {
            assert_eq!(Value::read(&whole[..end]), None, "{end}");
        }
        let longer = [&whole[..], &[0]].concat();
        assert_eq!(Value::read(&longer), None);
        let mut newer = whole;
        newer[0] = 16;
        assert_eq!(Value::read(&newer), None);
    }
}
