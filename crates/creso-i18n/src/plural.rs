//! Which plural form a language uses for a number (the CLDR rules for whole numbers).

pub(crate) const ONE: usize = 0;
pub(crate) const FEW: usize = 1;
pub(crate) const MANY: usize = 2;
pub(crate) const OTHER: usize = 3;

/// The rule named by `plural` in a language's `language.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluralRule {
    /// No plural forms: Chinese, Japanese, Korean.
    Other,
    /// 1 is singular: English, German, Spanish.
    OneOther,
    /// 0 and 1 are singular: French, Brazilian Portuguese.
    ZeroOneOther,
    /// Russian, Ukrainian.
    EastSlavic,
    Polish,
}

impl PluralRule {
    /// The rule for `plural` in `language.toml`. Fails to compile for an unknown name.
    pub(crate) const fn named(name: &str) -> Self {
        match name.as_bytes() {
            b"other" => Self::Other,
            b"zero_one_other" => Self::ZeroOneOther,
            b"east_slavic" => Self::EastSlavic,
            b"polish" => Self::Polish,
            known => {
                assert!(
                    matches!(known, b"one_other"),
                    "unknown plural rule in language.toml"
                );
                Self::OneOther
            }
        }
    }

    /// Index of the form in the order one, few, many, other.
    pub(crate) const fn form(self, count: u64) -> usize {
        let (ten, hundred) = (count % 10, count % 100);
        let one = match self {
            Self::Other => false,
            Self::OneOther | Self::Polish => count == 1,
            Self::ZeroOneOther => count <= 1,
            Self::EastSlavic => ten == 1 && hundred != 11,
        };
        let few = matches!(ten, 2..=4) && !matches!(hundred, 12..=14);
        match self {
            _ if one => ONE,
            Self::Other | Self::OneOther | Self::ZeroOneOther => OTHER,
            Self::EastSlavic | Self::Polish if few => FEW,
            Self::EastSlavic | Self::Polish => MANY,
        }
    }
}

/// A number that selects a plural form.
pub trait Count {
    /// The number without its sign; numbers beyond `u64` count as many.
    fn to_count(&self) -> u64;
}

macro_rules! impl_count {
    ($($number:ty),+) => {
        $(impl Count for $number {
            fn to_count(&self) -> u64 {
                u64::try_from(*self).unwrap_or(u64::MAX)
            }
        })+
    };
}

impl_count!(u8, u16, u32, u64, usize, i32, i64);

impl<T: Count + ?Sized> Count for &T {
    fn to_count(&self) -> u64 {
        (**self).to_count()
    }
}
