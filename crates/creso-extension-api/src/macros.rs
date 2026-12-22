//! Builder methods for the optional fields of the public types.
//!
//! Every public struct is `#[non_exhaustive]`, so extensions build values with `new` and these
//! `with_…` methods instead of struct literals. Each method returns `self` with one field set:
//!
//! - `copy`: a `Copy` value, stored as it is (`const fn`).
//! - `opt`: a `Copy` value, stored as `Some(value)` (`const fn`).
//! - `into`: anything that converts into the field's type.
//! - `some`: anything that converts into the inner type of an `Option` field, stored as
//!   `Some(…)`.

macro_rules! with {
    ($ty:ty { $($method:ident($field:ident: $kind:ident $arg:ty)),* $(,)? }) => {
        impl $ty {
            $( with!(@method $method $field $kind $arg); )*
        }
    };
    (@method $method:ident $field:ident copy $arg:ty) => {
        #[doc = concat!("Returns `self` with `", stringify!($field), "` set to `value`.")]
        #[must_use]
        pub const fn $method(mut self, value: $arg) -> Self {
            self.$field = value;
            self
        }
    };
    (@method $method:ident $field:ident opt $arg:ty) => {
        #[doc = concat!("Returns `self` with `", stringify!($field), "` set to `Some(value)`.")]
        #[must_use]
        pub const fn $method(mut self, value: $arg) -> Self {
            self.$field = Some(value);
            self
        }
    };
    (@method $method:ident $field:ident into $arg:ty) => {
        #[doc = concat!("Returns `self` with `", stringify!($field), "` set to `value`.")]
        #[must_use]
        pub fn $method(mut self, value: impl Into<$arg>) -> Self {
            self.$field = value.into();
            self
        }
    };
    (@method $method:ident $field:ident some $arg:ty) => {
        #[doc = concat!("Returns `self` with `", stringify!($field), "` set to `Some(value)`.")]
        #[must_use]
        pub fn $method(mut self, value: impl Into<$arg>) -> Self {
            self.$field = Some(value.into());
            self
        }
    };
}
