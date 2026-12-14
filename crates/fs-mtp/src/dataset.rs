//! PTP/MTP datasets: device, storage and object info, and object property lists (the
//! one-request folder listing). Decoded from untrusted bytes through [`Reader`]: every count
//! is capped and checked against the bytes actually present.

use crate::codec::{DecodeError, MAX_DATASET, Reader, Writer, format_date, parse_date};
use crate::ops::{format, prop};

/// Object size that means "4 GiB or more: ask for the 64-bit size property".
pub const SIZE_UNKNOWN: u32 = 0xFFFF_FFFF;

fn guard(bytes: &[u8]) -> Result<(), DecodeError> {
    if bytes.len() > MAX_DATASET {
        return Err(DecodeError::TooLarge {
            what: "dataset",
            len: bytes.len(),
        });
    }
    Ok(())
}

/// GetDeviceInfo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub vendor_extension: String,
    pub operations: Vec<u16>,
    pub events: Vec<u16>,
    pub manufacturer: String,
    pub model: String,
    pub version: String,
    pub serial: String,
}

impl DeviceInfo {
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        guard(bytes)?;
        let mut r = Reader::new(bytes);
        r.u16()?; // standard version
        r.u32()?; // vendor extension id
        r.u16()?; // vendor extension version
        let vendor_extension = r.string()?;
        r.u16()?; // functional mode
        let operations = r.array_u16()?;
        let events = r.array_u16()?;
        r.array_u16()?; // device properties
        r.array_u16()?; // capture formats
        r.array_u16()?; // playback formats
        Ok(Self {
            vendor_extension,
            operations,
            events,
            manufacturer: r.string()?,
            model: r.string()?,
            version: r.string()?,
            serial: r.string()?,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u16(100)
            .u32(6)
            .u16(100)
            .string(&self.vendor_extension)
            .u16(0);
        w.array_u16(&self.operations).array_u16(&self.events);
        w.array_u16(&[]).array_u16(&[]).array_u16(&[]);
        w.string(&self.manufacturer)
            .string(&self.model)
            .string(&self.version)
            .string(&self.serial);
        w.out
    }

    pub fn supports(&self, op: u16) -> bool {
        self.operations.contains(&op)
    }
}

/// GetStorageInfo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageInfo {
    pub storage_type: u16,
    pub filesystem: u16,
    /// 0 read-write, 1 read-only without delete, 2 read-only with delete.
    pub access: u16,
    pub capacity: u64,
    pub free: u64,
    pub description: String,
    pub label: String,
}

impl StorageInfo {
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        guard(bytes)?;
        let mut r = Reader::new(bytes);
        let storage_type = r.u16()?;
        let filesystem = r.u16()?;
        let access = r.u16()?;
        let capacity = r.u64()?;
        let free = r.u64()?;
        r.u32()?; // free space in objects
        Ok(Self {
            storage_type,
            filesystem,
            access,
            capacity,
            free,
            description: r.string()?,
            label: r.string()?,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u16(self.storage_type)
            .u16(self.filesystem)
            .u16(self.access)
            .u64(self.capacity)
            .u64(self.free)
            .u32(SIZE_UNKNOWN)
            .string(&self.description)
            .string(&self.label);
        w.out
    }

    pub fn read_only(&self) -> bool {
        self.access != 0
    }
}

/// One object as the listing needs it, from GetObjectInfo or a property list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Object {
    pub handle: u32,
    pub storage: u32,
    pub parent: u32,
    pub format: u16,
    pub name: String,
    /// Bytes; `None` when the device only said "4 GiB or more" and the 64-bit size was not
    /// fetched yet.
    pub size: Option<u64>,
    /// Unix seconds.
    pub modified: Option<i64>,
}

impl Object {
    pub fn is_dir(&self) -> bool {
        self.format == format::ASSOCIATION
    }
}

/// GetObjectInfo / SendObjectInfo dataset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectInfo {
    pub storage: u32,
    pub format: u16,
    pub size: u32,
    pub parent: u32,
    pub name: String,
    pub created: Option<i64>,
    pub modified: Option<i64>,
}

impl ObjectInfo {
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        guard(bytes)?;
        let mut r = Reader::new(bytes);
        let storage = r.u32()?;
        let format = r.u16()?;
        r.u16()?; // protection status
        let size = r.u32()?;
        r.u16()?; // thumb format
        r.skip(4 * 6)?; // thumb size/width/height, image width/height/depth
        let parent = r.u32()?;
        r.u16()?; // association type
        r.u32()?; // association description
        r.u32()?; // sequence number
        let name = r.string()?;
        let created = parse_date(&r.string()?);
        let modified = parse_date(&r.string()?);
        Ok(Self {
            storage,
            format,
            size,
            parent,
            name,
            created,
            modified,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u32(self.storage).u16(self.format).u16(0).u32(self.size);
        w.u16(0).u32(0).u32(0).u32(0).u32(0).u32(0).u32(0);
        w.u32(self.parent);
        // Association type 1 (generic folder) for folders, as Android expects.
        w.u16(u16::from(self.format == format::ASSOCIATION))
            .u32(0)
            .u32(0);
        w.string(&self.name);
        w.string(&self.created.map(format_date).unwrap_or_default());
        w.string(&self.modified.map(format_date).unwrap_or_default());
        w.string("");
        w.out
    }

    /// The listing entry for `handle`.
    pub fn object(&self, handle: u32) -> Object {
        Object {
            handle,
            storage: self.storage,
            parent: self.parent,
            format: self.format,
            name: self.name.clone(),
            size: (self.size != SIZE_UNKNOWN).then_some(u64::from(self.size)),
            modified: self.modified,
        }
    }
}

/// A property value from a property list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Int(i128),
    Uint(u128),
    Str(String),
    /// Arrays are skipped, not kept: no listing property needs one.
    Array,
}

impl Value {
    fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Uint(v) => u64::try_from(*v).ok(),
            Self::Int(v) => u64::try_from(*v).ok(),
            _ => None,
        }
    }
}

fn value(r: &mut Reader<'_>, datatype: u16) -> Result<Value, DecodeError> {
    Ok(match datatype {
        0x0001 => Value::Int(i128::from(r.u8()? as i8)),
        0x0002 => Value::Uint(u128::from(r.u8()?)),
        0x0003 => Value::Int(i128::from(r.u16()? as i16)),
        0x0004 => Value::Uint(u128::from(r.u16()?)),
        0x0005 => Value::Int(i128::from(r.u32()? as i32)),
        0x0006 => Value::Uint(u128::from(r.u32()?)),
        0x0007 => Value::Int(i128::from(r.u64()? as i64)),
        0x0008 => Value::Uint(u128::from(r.u64()?)),
        0x0009 | 0x000A => {
            let lo = u128::from(r.u64()?);
            let hi = u128::from(r.u64()?);
            let v = (hi << 64) | lo;
            if datatype == 0x0009 {
                Value::Int(v as i128)
            } else {
                Value::Uint(v)
            }
        }
        0xFFFF => Value::Str(r.string()?),
        0x4001..=0x400A => {
            let width = match datatype & 0xFF {
                1 | 2 => 1,
                3 | 4 => 2,
                5 | 6 => 4,
                7 | 8 => 8,
                _ => 16,
            };
            let n = r.count(width)?;
            r.skip(n * width)?;
            Value::Array
        }
        _ => return Err(DecodeError::Invalid("property type")),
    })
}

/// One element of a GetObjectPropList answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropEntry {
    pub handle: u32,
    pub code: u16,
    pub value: Value,
}

/// Decode a GetObjectPropList dataset.
pub fn decode_prop_list(bytes: &[u8]) -> Result<Vec<PropEntry>, DecodeError> {
    guard(bytes)?;
    let mut r = Reader::new(bytes);
    // Smallest element: handle, code, type and a one-byte value.
    let n = r.count(9)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let handle = r.u32()?;
        let code = r.u16()?;
        let datatype = r.u16()?;
        out.push(PropEntry {
            handle,
            code,
            value: value(&mut r, datatype)?,
        });
    }
    Ok(out)
}

/// Encode a property list (the fake device and tests).
pub fn encode_prop_list(entries: &[PropEntry]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(entries.len() as u32);
    for e in entries {
        w.u32(e.handle).u16(e.code);
        match &e.value {
            Value::Str(s) => {
                w.u16(0xFFFF).string(s);
            }
            Value::Int(v) => {
                w.u16(0x0007).u64(*v as i64 as u64);
            }
            Value::Uint(v) => {
                w.u16(0x0008).u64(*v as u64);
            }
            Value::Array => {
                w.u16(0x4006).u32(0);
            }
        }
    }
    w.out
}

/// Fold a property list into objects, in the order the device first named each handle.
/// Objects without a name are dropped (the name is what the listing shows and validates).
pub fn objects_from_props(entries: &[PropEntry]) -> Vec<Object> {
    let mut order: Vec<u32> = Vec::new();
    let mut map: std::collections::HashMap<u32, Object> = std::collections::HashMap::new();
    for e in entries {
        let o = map.entry(e.handle).or_insert_with(|| {
            order.push(e.handle);
            Object {
                handle: e.handle,
                ..Object::default()
            }
        });
        match (e.code, &e.value) {
            (prop::STORAGE_ID, v) => o.storage = v.as_u64().unwrap_or(0) as u32,
            (prop::OBJECT_FORMAT, v) => o.format = v.as_u64().unwrap_or(0) as u16,
            (prop::PARENT_OBJECT, v) => o.parent = v.as_u64().unwrap_or(0) as u32,
            (prop::OBJECT_SIZE, v) => o.size = v.as_u64(),
            (prop::OBJECT_FILE_NAME, Value::Str(s)) => o.name.clone_from(s),
            (prop::DATE_MODIFIED, Value::Str(s)) => o.modified = parse_date(s),
            _ => {}
        }
    }
    order
        .into_iter()
        .filter_map(|h| map.remove(&h))
        .filter(|o| !o.name.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_info_round_trips() {
        let d = DeviceInfo {
            vendor_extension: "microsoft.com: 1.0; android.com: 1.0;".into(),
            operations: vec![0x1001, 0x1002, 0x9805, 0x95C1],
            events: vec![0x4002],
            manufacturer: "Google".into(),
            model: "Pixel 7".into(),
            version: "1.0".into(),
            serial: "2C191FDH2007AC".into(),
        };
        assert_eq!(DeviceInfo::decode(&d.encode()), Ok(d.clone()));
        assert!(d.supports(0x9805));
    }

    #[test]
    fn storage_info_round_trips() {
        let s = StorageInfo {
            storage_type: 3,
            filesystem: 2,
            access: 0,
            capacity: 128 << 30,
            free: 40 << 30,
            description: "Internal shared storage".into(),
            label: String::new(),
        };
        assert_eq!(StorageInfo::decode(&s.encode()), Ok(s.clone()));
        assert!(!s.read_only());
    }

    #[test]
    fn object_info_round_trips() {
        let o = ObjectInfo {
            storage: 0x0001_0001,
            format: format::UNDEFINED,
            size: 1234,
            parent: 7,
            name: "IMG_0001.jpg".into(),
            created: Some(1_700_000_000),
            modified: Some(1_700_000_100),
        };
        let back = ObjectInfo::decode(&o.encode());
        assert_eq!(back, Ok(o.clone()));
        let obj = o.object(42);
        assert_eq!(
            (obj.handle, obj.size, obj.is_dir()),
            (42, Some(1234), false)
        );
        let big = ObjectInfo {
            size: SIZE_UNKNOWN,
            ..o
        };
        assert_eq!(big.object(1).size, None);
    }

    #[test]
    fn property_lists_fold_into_objects() {
        let e = |handle, code, value| PropEntry {
            handle,
            code,
            value,
        };
        let list = vec![
            e(5, prop::OBJECT_FILE_NAME, Value::Str("DCIM".into())),
            e(
                5,
                prop::OBJECT_FORMAT,
                Value::Uint(u128::from(format::ASSOCIATION)),
            ),
            e(6, prop::OBJECT_FILE_NAME, Value::Str("a.jpg".into())),
            e(6, prop::OBJECT_SIZE, Value::Uint(5 << 30)),
            e(6, prop::DATE_MODIFIED, Value::Str("20240101T120000".into())),
            e(7, prop::OBJECT_SIZE, Value::Uint(1)),
        ];
        let bytes = encode_prop_list(&list);
        let back = decode_prop_list(&bytes).unwrap_or_default();
        assert_eq!(back, list);
        let objects = objects_from_props(&back);
        assert_eq!(objects.len(), 2, "the nameless object is dropped");
        assert!(objects[0].is_dir());
        assert_eq!(objects[1].size, Some(5 << 30));
        assert_eq!(objects[1].modified, parse_date("20240101T120000"));
    }

    #[test]
    fn hostile_property_lists_fail_cleanly() {
        // Claims a million elements, carries one.
        let mut w = Writer::default();
        w.u32(1_000_000)
            .u32(1)
            .u16(prop::OBJECT_SIZE)
            .u16(0x0006)
            .u32(9);
        assert!(decode_prop_list(&w.out).is_err());
        // Unknown value type.
        let mut w = Writer::default();
        w.u32(1).u32(1).u16(prop::OBJECT_SIZE).u16(0x1234).u32(9);
        assert_eq!(
            decode_prop_list(&w.out),
            Err(DecodeError::Invalid("property type"))
        );
        // An array value claiming more than is there.
        let mut w = Writer::default();
        w.u32(1).u32(1).u16(0xDC99).u16(0x4006).u32(3_000_000);
        assert!(decode_prop_list(&w.out).is_err());
    }
}
