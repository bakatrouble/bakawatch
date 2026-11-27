//! The serde name of a unit variant, read from the enum's own `Serialize`
//! impl. A small serializer accepts only unit variants and returns the name
//! serde wrote, so the `rename` and `rename_all` attributes are the one
//! source of the spelling; [`variant_str!`](crate::variant_str) turns that
//! into an `as_str` method.

use std::fmt;

use serde::Serialize;
use serde::ser::{Error as _, Impossible, Serializer};

/// The value was not a unit variant of an enum.
#[derive(Debug)]
pub(crate) struct NotUnitVariant(String);

impl fmt::Display for NotUnitVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a unit variant: {}", self.0)
    }
}

impl std::error::Error for NotUnitVariant {}

impl serde::ser::Error for NotUnitVariant {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

/// A serializer that answers only for unit variants.
struct VariantName {}

type Name = &'static str;
type Result = std::result::Result<Name, NotUnitVariant>;

macro_rules! reject {
    ($($method:ident($($arg:ty),*);)*) => {
        $(
            fn $method(self, $(_: $arg),*) -> Result {
                Err(NotUnitVariant::custom(stringify!($method)))
            }
        )*
    };
}

impl Serializer for &mut VariantName {
    type Ok = Name;
    type Error = NotUnitVariant;
    type SerializeSeq = Impossible<Name, NotUnitVariant>;
    type SerializeTuple = Impossible<Name, NotUnitVariant>;
    type SerializeTupleStruct = Impossible<Name, NotUnitVariant>;
    type SerializeTupleVariant = Impossible<Name, NotUnitVariant>;
    type SerializeMap = Impossible<Name, NotUnitVariant>;
    type SerializeStruct = Impossible<Name, NotUnitVariant>;
    type SerializeStructVariant = Impossible<Name, NotUnitVariant>;

    reject! {
        serialize_bool(bool);
        serialize_i8(i8);
        serialize_i16(i16);
        serialize_i32(i32);
        serialize_i64(i64);
        serialize_u8(u8);
        serialize_u16(u16);
        serialize_u32(u32);
        serialize_u64(u64);
        serialize_f32(f32);
        serialize_f64(f64);
        serialize_char(char);
        serialize_str(&str);
        serialize_bytes(&[u8]);
        serialize_none();
        serialize_unit();
        serialize_unit_struct(&'static str);
    }

    fn serialize_some<T: ?Sized + Serialize>(self, _: &T) -> Result {
        Err(NotUnitVariant::custom("some"))
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> Result {
        Ok(variant)
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _: &'static str, _: &T) -> Result {
        Err(NotUnitVariant::custom("newtype_struct"))
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: &T,
    ) -> Result {
        Err(NotUnitVariant::custom(variant))
    }

    fn serialize_seq(
        self,
        _: Option<usize>,
    ) -> std::result::Result<Self::SerializeSeq, NotUnitVariant> {
        Err(NotUnitVariant::custom("seq"))
    }

    fn serialize_tuple(
        self,
        _: usize,
    ) -> std::result::Result<Self::SerializeTuple, NotUnitVariant> {
        Err(NotUnitVariant::custom("tuple"))
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> std::result::Result<Self::SerializeTupleStruct, NotUnitVariant> {
        Err(NotUnitVariant::custom("tuple_struct"))
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> std::result::Result<Self::SerializeTupleVariant, NotUnitVariant> {
        Err(NotUnitVariant::custom(variant))
    }

    fn serialize_map(
        self,
        _: Option<usize>,
    ) -> std::result::Result<Self::SerializeMap, NotUnitVariant> {
        Err(NotUnitVariant::custom("map"))
    }

    fn serialize_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> std::result::Result<Self::SerializeStruct, NotUnitVariant> {
        Err(NotUnitVariant::custom("struct"))
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> std::result::Result<Self::SerializeStructVariant, NotUnitVariant> {
        Err(NotUnitVariant::custom(variant))
    }
}

/// The serde name of a unit variant. Fails for any other value.
pub(crate) fn variant_name<T: Serialize + ?Sized>(value: &T) -> Result {
    let mut serializer = VariantName {};
    value.serialize(&mut serializer)
}

/// `impl $ty { pub fn as_str(self) -> &'static str }`, the serde name of the
/// variant. A value that is not a unit variant reads as `""`; for the enums
/// this is used on, that cannot happen.
macro_rules! variant_str {
    ($ty:ty) => {
        impl $ty {
            /// The serde name of this variant: its `rename` or `rename_all` spelling.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                $crate::variant_name::variant_name(&self).unwrap_or_default()
            }
        }
    };
}
pub(crate) use variant_str;
