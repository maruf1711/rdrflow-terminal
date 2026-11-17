#![allow(dead_code)]
//! Minimal protobuf wire-format encoder/decoder (proto2/proto3 compatible on the wire).
//!
//! No schema, no codegen: messages are written field by field with [`Writer`] and decoded
//! into a flat list of `(field number, Value)` pairs ([`Msg`]) with typed getters.
//! Repeated fields are simply several entries with the same field number (packed
//! encodings of scalar repeated fields are understood by the `*_all` getters too).

/// One decoded field value, by wire type.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Wire type 0: int32/int64/uint32/uint64/bool/enum (sint* needs zig-zag decoding).
    Varint(u64),
    /// Wire type 1: fixed64/sfixed64/double.
    Fixed64(u64),
    /// Wire type 2: string/bytes/embedded message/packed repeated.
    Bytes(Vec<u8>),
    /// Wire type 5: fixed32/sfixed32/float.
    Fixed32(u32),
}

const WT_VARINT: u32 = 0;
const WT_FIXED64: u32 = 1;
const WT_LEN: u32 = 2;
const WT_FIXED32: u32 = 5;

// ---------------------------------------------------------------- encoding

/// Append-only protobuf message writer.
#[derive(Default, Clone, Debug)]
pub struct Writer {
    buf: Vec<u8>,
}

pub fn put_varint(buf: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        buf.push((v as u8) | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

impl Writer {
    pub fn new() -> Self {
        Self { buf: Vec::with_capacity(64) }
    }

    fn key(&mut self, field: u32, wt: u32) {
        put_varint(&mut self.buf, ((field as u64) << 3) | wt as u64);
    }

    /// uint32/uint64/enum/bool-style varint.
    pub fn uint64(&mut self, field: u32, v: u64) -> &mut Self {
        self.key(field, WT_VARINT);
        put_varint(&mut self.buf, v);
        self
    }

    pub fn uint32(&mut self, field: u32, v: u32) -> &mut Self {
        self.uint64(field, v as u64)
    }

    /// int64 (negative values are 10-byte two's complement varints).
    pub fn int64(&mut self, field: u32, v: i64) -> &mut Self {
        self.uint64(field, v as u64)
    }

    /// int32 (negative values are sign-extended to 64 bits, as protobuf requires).
    pub fn int32(&mut self, field: u32, v: i32) -> &mut Self {
        self.uint64(field, v as i64 as u64)
    }

    /// sint32/sint64 (zig-zag).
    pub fn sint64(&mut self, field: u32, v: i64) -> &mut Self {
        self.uint64(field, ((v << 1) ^ (v >> 63)) as u64)
    }

    pub fn bool(&mut self, field: u32, v: bool) -> &mut Self {
        self.uint64(field, v as u64)
    }

    pub fn fixed64(&mut self, field: u32, v: u64) -> &mut Self {
        self.key(field, WT_FIXED64);
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub fn fixed32(&mut self, field: u32, v: u32) -> &mut Self {
        self.key(field, WT_FIXED32);
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub fn double(&mut self, field: u32, v: f64) -> &mut Self {
        self.fixed64(field, v.to_bits())
    }

    pub fn float(&mut self, field: u32, v: f32) -> &mut Self {
        self.fixed32(field, v.to_bits())
    }

    pub fn bytes(&mut self, field: u32, v: &[u8]) -> &mut Self {
        self.key(field, WT_LEN);
        put_varint(&mut self.buf, v.len() as u64);
        self.buf.extend_from_slice(v);
        self
    }

    pub fn string(&mut self, field: u32, v: &str) -> &mut Self {
        self.bytes(field, v.as_bytes())
    }

    /// Embedded message.
    pub fn message(&mut self, field: u32, m: &Writer) -> &mut Self {
        self.bytes(field, &m.buf)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    pub fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }
}

// ---------------------------------------------------------------- decoding

fn read_varint(data: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut v: u64 = 0;
    let mut shift = 0u32;
    loop {
        let b = *data.get(*pos).ok_or_else(|| "truncated varint".to_string())?;
        *pos += 1;
        if shift == 63 && b > 1 {
            return Err("varint overflows 64 bits".into());
        }
        v |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Ok(v);
        }
        shift += 7;
        if shift > 63 {
            return Err("varint too long".into());
        }
    }
}

/// A decoded message: fields in wire order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Msg {
    pub fields: Vec<(u32, Value)>,
}

impl Msg {
    pub fn decode(data: &[u8]) -> Result<Msg, String> {
        let mut fields = Vec::new();
        let mut pos = 0usize;
        while pos < data.len() {
            let key = read_varint(data, &mut pos)?;
            let field = (key >> 3) as u32;
            if field == 0 || (key >> 3) > 0x1FFF_FFFF {
                return Err(format!("invalid field number {}", key >> 3));
            }
            let value = match (key & 7) as u32 {
                WT_VARINT => Value::Varint(read_varint(data, &mut pos)?),
                WT_FIXED64 => {
                    let b = data.get(pos..pos + 8).ok_or("truncated fixed64")?;
                    pos += 8;
                    Value::Fixed64(u64::from_le_bytes(b.try_into().unwrap()))
                }
                WT_LEN => {
                    let len = read_varint(data, &mut pos)? as usize;
                    let end = pos.checked_add(len).ok_or("length overflow")?;
                    let b = data.get(pos..end).ok_or("truncated length-delimited field")?;
                    pos = end;
                    Value::Bytes(b.to_vec())
                }
                WT_FIXED32 => {
                    let b = data.get(pos..pos + 4).ok_or("truncated fixed32")?;
                    pos += 4;
                    Value::Fixed32(u32::from_le_bytes(b.try_into().unwrap()))
                }
                wt => return Err(format!("unsupported wire type {wt} (field {field})")),
            };
            fields.push((field, value));
        }
        Ok(Msg { fields })
    }

    /// Last occurrence of a field (protobuf "last one wins" for optional scalars).
    pub fn get(&self, field: u32) -> Option<&Value> {
        self.fields.iter().rev().find(|(f, _)| *f == field).map(|(_, v)| v)
    }

    pub fn all(&self, field: u32) -> impl Iterator<Item = &Value> {
        self.fields.iter().filter(move |(f, _)| *f == field).map(|(_, v)| v)
    }

    pub fn has(&self, field: u32) -> bool {
        self.fields.iter().any(|(f, _)| *f == field)
    }

    pub fn u64(&self, field: u32) -> Option<u64> {
        match self.get(field)? {
            Value::Varint(v) => Some(*v),
            Value::Fixed64(v) => Some(*v),
            Value::Fixed32(v) => Some(*v as u64),
            Value::Bytes(_) => None,
        }
    }

    pub fn u32(&self, field: u32) -> Option<u32> {
        self.u64(field).map(|v| v as u32)
    }

    /// int64 (two's complement varint).
    pub fn i64(&self, field: u32) -> Option<i64> {
        match self.get(field)? {
            Value::Varint(v) => Some(*v as i64),
            Value::Fixed64(v) => Some(*v as i64),
            Value::Fixed32(v) => Some(*v as i32 as i64),
            Value::Bytes(_) => None,
        }
    }

    /// int32/enum (truncates the sign-extended varint).
    pub fn i32(&self, field: u32) -> Option<i32> {
        self.i64(field).map(|v| v as i32)
    }

    /// sint32/sint64 (zig-zag).
    pub fn sint64(&self, field: u32) -> Option<i64> {
        match self.get(field)? {
            Value::Varint(v) => Some(((*v >> 1) as i64) ^ -((*v & 1) as i64)),
            _ => None,
        }
    }

    pub fn bool(&self, field: u32) -> Option<bool> {
        self.u64(field).map(|v| v != 0)
    }

    /// double (fixed64) or float (fixed32).
    pub fn f64(&self, field: u32) -> Option<f64> {
        match self.get(field)? {
            Value::Fixed64(v) => Some(f64::from_bits(*v)),
            Value::Fixed32(v) => Some(f32::from_bits(*v) as f64),
            _ => None,
        }
    }

    pub fn bytes(&self, field: u32) -> Option<&[u8]> {
        match self.get(field)? {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn str(&self, field: u32) -> Option<&str> {
        std::str::from_utf8(self.bytes(field)?).ok()
    }

    /// String value or "" when absent.
    pub fn string(&self, field: u32) -> String {
        self.bytes(field).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
    }

    /// Embedded message.
    pub fn message(&self, field: u32) -> Option<Msg> {
        Msg::decode(self.bytes(field)?).ok()
    }

    /// All values of a repeated string field.
    pub fn strings(&self, field: u32) -> Vec<String> {
        self.all(field)
            .filter_map(|v| match v {
                Value::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
                _ => None,
            })
            .collect()
    }

    /// All values of a repeated varint field (unpacked or packed), as raw u64.
    pub fn u64_all(&self, field: u32) -> Vec<u64> {
        let mut out = Vec::new();
        for v in self.all(field) {
            match v {
                Value::Varint(x) => out.push(*x),
                Value::Fixed64(x) => out.push(*x),
                Value::Fixed32(x) => out.push(*x as u64),
                Value::Bytes(b) => {
                    let mut pos = 0;
                    while pos < b.len() {
                        match read_varint(b, &mut pos) {
                            Ok(x) => out.push(x),
                            Err(_) => break,
                        }
                    }
                }
            }
        }
        out
    }

    /// All values of a repeated int32/int64 field.
    pub fn i64_all(&self, field: u32) -> Vec<i64> {
        self.u64_all(field).into_iter().map(|v| v as i64).collect()
    }

    /// All values of a repeated double field (unpacked or packed).
    pub fn f64_all(&self, field: u32) -> Vec<f64> {
        let mut out = Vec::new();
        for v in self.all(field) {
            match v {
                Value::Fixed64(x) => out.push(f64::from_bits(*x)),
                Value::Fixed32(x) => out.push(f32::from_bits(*x) as f64),
                Value::Bytes(b) => {
                    for c in b.chunks_exact(8) {
                        out.push(f64::from_le_bytes(c.try_into().unwrap()));
                    }
                }
                Value::Varint(_) => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_boundaries() {
        for &v in &[0u64, 1, 127, 128, 300, 16383, 16384, u32::MAX as u64, u64::MAX] {
            let mut b = Vec::new();
            put_varint(&mut b, v);
            let mut pos = 0;
            assert_eq!(read_varint(&b, &mut pos).unwrap(), v);
            assert_eq!(pos, b.len());
        }
        let mut b = Vec::new();
        put_varint(&mut b, 300);
        assert_eq!(b, [0xAC, 0x02]);
    }

    #[test]
    fn known_encodings() {
        // Canonical examples from the protobuf encoding guide.
        let mut w = Writer::new();
        w.int32(1, 150);
        assert_eq!(w.as_bytes(), [0x08, 0x96, 0x01]);
        let mut w = Writer::new();
        w.string(2, "testing");
        assert_eq!(w.as_bytes(), [0x12, 0x07, b't', b'e', b's', b't', b'i', b'n', b'g']);
        // Rithmic template_id = 16 on field 154467: key = 154467 << 3 = 1235736.
        let mut w = Writer::new();
        w.int32(154467, 16);
        assert_eq!(w.as_bytes(), [0x98, 0xB6, 0x4B, 0x10]);
    }

    #[test]
    fn round_trip_all_types() {
        let mut inner = Writer::new();
        inner.string(1, "inner").int32(2, -7);
        let mut w = Writer::new();
        w.int32(154467, 10)
            .int32(3, -1)
            .int64(4, i64::MIN)
            .uint64(5, u64::MAX)
            .sint64(6, -123456789)
            .bool(7, true)
            .double(100019, 2345.75)
            .float(8, 1.5)
            .fixed32(9, 0xDEADBEEF)
            .fixed64(10, 0x0123_4567_89AB_CDEF)
            .string(132760, "hello")
            .string(132760, "wörld")
            .bytes(11, &[0, 255, 1])
            .message(12, &inner);
        let bytes = w.finish();
        let m = Msg::decode(&bytes).unwrap();
        assert_eq!(m.fields.len(), 14);
        assert_eq!(m.i32(154467), Some(10));
        assert_eq!(m.i32(3), Some(-1));
        assert_eq!(m.i64(3), Some(-1));
        assert_eq!(m.i64(4), Some(i64::MIN));
        assert_eq!(m.u64(5), Some(u64::MAX));
        assert_eq!(m.sint64(6), Some(-123456789));
        assert_eq!(m.bool(7), Some(true));
        assert_eq!(m.f64(100019), Some(2345.75));
        assert_eq!(m.f64(8), Some(1.5));
        assert_eq!(m.u32(9), Some(0xDEADBEEF));
        assert_eq!(m.u64(10), Some(0x0123_4567_89AB_CDEF));
        assert_eq!(m.strings(132760), vec!["hello".to_string(), "wörld".to_string()]);
        assert_eq!(m.str(132760), Some("wörld")); // last one wins
        assert_eq!(m.bytes(11), Some(&[0u8, 255, 1][..]));
        let im = m.message(12).unwrap();
        assert_eq!(im.string(1), "inner");
        assert_eq!(im.i32(2), Some(-7));
        assert!(m.has(7) && !m.has(999));
        assert_eq!(m.get(999), None);
        assert_eq!(m.string(999), "");
    }

    #[test]
    fn negative_int32_is_ten_bytes() {
        let mut w = Writer::new();
        w.int32(1, -1);
        assert_eq!(w.as_bytes().len(), 1 + 10);
    }

    #[test]
    fn repeated_and_packed() {
        let mut w = Writer::new();
        w.int32(119202, 1_700_000_000).int32(119202, 1_700_000_001).int32(119202, -5);
        let mut packed = Vec::new();
        for v in [3u64, 270, 86942] {
            put_varint(&mut packed, v);
        }
        w.bytes(4, &packed); // canonical packed example: 22 06 03 8E 02 9E A7 05
        w.double(5, 1.25).double(5, -2.5);
        let m = Msg::decode(&w.finish()).unwrap();
        assert_eq!(m.i64_all(119202), vec![1_700_000_000, 1_700_000_001, -5]);
        assert_eq!(m.u64_all(4), vec![3, 270, 86942]);
        assert_eq!(m.f64_all(5), vec![1.25, -2.5]);
        assert!(m.i64_all(77).is_empty());
    }

    #[test]
    fn malformed_input_is_an_error() {
        assert!(Msg::decode(&[0x08]).is_err()); // key without value
        assert!(Msg::decode(&[0x12, 0x05, b'a']).is_err()); // short length-delimited
        assert!(Msg::decode(&[0x09, 1, 2, 3]).is_err()); // short fixed64
        assert!(Msg::decode(&[0x0D, 1, 2]).is_err()); // short fixed32
        assert!(Msg::decode(&[0x0B]).is_err()); // group wire type
        assert!(Msg::decode(&[0x00, 0x00]).is_err()); // field number 0
        assert!(Msg::decode(&[0x08, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01]).is_err());
        assert_eq!(Msg::decode(&[]).unwrap().fields.len(), 0);
    }
}
