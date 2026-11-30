//! Host runtime embedded in every generated Rust translation unit.
//!
//! It is deliberately dependency-free: generated programs need only `rustc`
//! (or `cargo build`) on a Tier-1 host.

/// Runtime prelude injected at the top of generated source.
pub const PRELUDE: &str = r#"
#[allow(dead_code, unused_mut, unused_variables, non_snake_case, non_camel_case_types)]
pub mod astra_rt {
    use std::fmt;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ParseIntError;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OverflowError;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SliceError;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ChannelError;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TaskError;

    pub trait AstraDisplay {
        fn astra_display(&self) -> String;
    }

    impl<T: AstraDisplay + ?Sized> AstraDisplay for &T {
        fn astra_display(&self) -> String { (*self).astra_display() }
    }
    impl AstraDisplay for String {
        fn astra_display(&self) -> String { self.clone() }
    }
    impl AstraDisplay for str {
        fn astra_display(&self) -> String { self.to_owned() }
    }
    impl AstraDisplay for char {
        fn astra_display(&self) -> String { self.to_string() }
    }
    impl AstraDisplay for bool {
        fn astra_display(&self) -> String { self.to_string() }
    }
    impl AstraDisplay for () {
        fn astra_display(&self) -> String { "()".to_owned() }
    }
    macro_rules! display_int {
        ($($ty:ty),*) => { $(impl AstraDisplay for $ty {
            fn astra_display(&self) -> String { self.to_string() }
        })* };
    }
    display_int!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);
    macro_rules! display_float {
        ($($ty:ty),*) => { $(impl AstraDisplay for $ty {
            fn astra_display(&self) -> String {
                if self.is_finite() && self.fract() == 0.0 {
                    format!("{:.1}", self)
                } else {
                    self.to_string()
                }
            }
        })* };
    }
    display_float!(f32, f64);

    impl<T: AstraDisplay> AstraDisplay for Option<T> {
        fn astra_display(&self) -> String {
            match self {
                Some(value) => format!("Some({})", value.astra_display()),
                None => "None".to_owned(),
            }
        }
    }
    impl<T: AstraDisplay, E: AstraDisplay> AstraDisplay for Result<T, E> {
        fn astra_display(&self) -> String {
            match self {
                Ok(value) => format!("Ok({})", value.astra_display()),
                Err(error) => format!("Err({})", error.astra_display()),
            }
        }
    }
    impl<T: AstraDisplay> AstraDisplay for Vec<T> {
        fn astra_display(&self) -> String {
            let parts: Vec<String> = self.iter().map(AstraDisplay::astra_display).collect();
            format!("[{}]", parts.join(", "))
        }
    }

    impl<T: AstraDisplay> AstraDisplay for [T] {
        fn astra_display(&self) -> String {
            let parts: Vec<String> = self.iter().map(AstraDisplay::astra_display).collect();
            format!("[{}]", parts.join(", "))
        }
    }

    impl<T: AstraDisplay, const N: usize> AstraDisplay for [T; N] {
        fn astra_display(&self) -> String {
            self.as_slice().astra_display()
        }
    }

    macro_rules! display_tuple {
        ($($name:ident),+) => {
            impl<$($name: AstraDisplay),+> AstraDisplay for ($($name,)+) {
                #[allow(non_snake_case)]
                fn astra_display(&self) -> String {
                    let ($($name,)+) = self;
                    let parts: Vec<String> = vec![$($name.astra_display()),+];
                    format!("({})", parts.join(", "))
                }
            }
        };
    }
    display_tuple!(A);
    display_tuple!(A, B);
    display_tuple!(A, B, C);
    display_tuple!(A, B, C, D);

    macro_rules! display_error {
        ($($ty:ty),*) => { $(impl AstraDisplay for $ty {
            fn astra_display(&self) -> String { stringify!($ty).to_owned() }
        })* };
    }
    display_error!(ParseIntError, OverflowError, SliceError, ChannelError, TaskError);

    /// Insertion-ordered map. Neo Astra maps are specified as ordered; Rust's
    /// `HashMap` is not, so the generated code uses a small vector-backed map.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct OrderedMap<K, V> {
        entries: Vec<(K, V)>,
    }

    impl<K, V> Default for OrderedMap<K, V> {
        fn default() -> Self { Self { entries: Vec::new() } }
    }

    impl<K, V> OrderedMap<K, V>
    where
        K: PartialEq,
    {
        pub fn new() -> Self { Self::default() }
        pub fn len(&self) -> usize { self.entries.len() }
        pub fn is_empty(&self) -> bool { self.entries.is_empty() }

        pub fn insert(&mut self, key: impl Into<K>, value: V) -> Option<V> {
            let key = key.into();
            if let Some(entry) = self.entries.iter_mut().find(|(candidate, _)| *candidate == key) {
                return Some(std::mem::replace(&mut entry.1, value));
            }
            self.entries.push((key, value));
            None
        }

        pub fn get<Q: ?Sized>(&self, key: &Q) -> Option<&V>
        where
            K: std::borrow::Borrow<Q>,
            Q: PartialEq,
        {
            self.entries
                .iter()
                .find(|(candidate, _)| candidate.borrow() == key)
                .map(|(_, value)| value)
        }

        pub fn get_mut<Q: ?Sized>(&mut self, key: &Q) -> Option<&mut V>
        where
            K: std::borrow::Borrow<Q>,
            Q: PartialEq,
        {
            self.entries
                .iter_mut()
                .find(|(candidate, _)| candidate.borrow() == key)
                .map(|(_, value)| value)
        }

        pub fn contains_key<Q: ?Sized>(&self, key: &Q) -> bool
        where
            K: std::borrow::Borrow<Q>,
            Q: PartialEq,
        {
            self.get(key).is_some()
        }

        pub fn remove<Q: ?Sized>(&mut self, key: &Q) -> Option<V>
        where
            K: std::borrow::Borrow<Q>,
            Q: PartialEq,
        {
            let index = self
                .entries
                .iter()
                .position(|(candidate, _)| candidate.borrow() == key)?;
            Some(self.entries.remove(index).1)
        }

        pub fn keys(&self) -> Vec<&K> {
            self.entries.iter().map(|(key, _)| key).collect()
        }

        pub fn values(&self) -> Vec<&V> {
            self.entries.iter().map(|(_, value)| value).collect()
        }
    }

    impl<K: AstraDisplay, V: AstraDisplay> AstraDisplay for OrderedMap<K, V> {
        fn astra_display(&self) -> String {
            let parts: Vec<String> = self
                .entries
                .iter()
                .map(|(key, value)| format!("{}: {}", key.astra_display(), value.astra_display()))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }

    pub fn print<T: AstraDisplay>(value: &T) {
        use std::io::Write;
        let _ = std::io::stdout().write_all(value.astra_display().as_bytes());
        let _ = std::io::stdout().flush();
    }

    pub fn println<T: AstraDisplay>(value: &T) {
        let line = format!("{}\n", value.astra_display());
        use std::io::Write;
        let _ = std::io::stdout().write_all(line.as_bytes());
        let _ = std::io::stdout().flush();
    }

    pub fn assert_cond(condition: bool, message: &str) {
        assert!(condition, "{}", message);
    }

    pub fn parse_int(text: &str) -> Result<i32, ParseIntError> {
        text.parse::<i32>().map_err(|_| ParseIntError)
    }

    /// Reads one line from stdin with its line ending removed. The `io`
    /// foreign module maps to these helpers so interactive programs can be
    /// driven by piped input in tests.
    pub fn read_line() -> String {
        use std::io::BufRead;
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        line
    }

    pub fn read_int() -> Result<i32, ParseIntError> {
        parse_int(&read_line())
    }

    /// Byte-range slicing for the two slice-like built-ins. Neo Astra slices
    /// use byte offsets; string slices must land on UTF-8 boundaries.
    pub trait AstraSlice {
        type Output;
        fn astra_slice(&self, start: i32, end: i32) -> Self::Output;
    }

    impl AstraSlice for String {
        type Output = Result<String, SliceError>;
        fn astra_slice(&self, start: i32, end: i32) -> Self::Output {
            str_slice(self, start, end)
        }
    }

    impl AstraSlice for Vec<u8> {
        type Output = Vec<u8>;
        fn astra_slice(&self, start: i32, end: i32) -> Self::Output {
            bytes_slice(self, start, end)
        }
    }

    pub fn bytes_new(length: i32) -> Vec<u8> {
        vec![0u8; length.max(0) as usize]
    }

    pub fn str_bytes(text: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    pub fn str_chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    pub fn str_char_count(text: &str) -> usize {
        text.chars().count()
    }

    pub fn str_byte_at(text: &str, index: i32) -> Option<u8> {
        if index < 0 { None } else { text.as_bytes().get(index as usize).copied() }
    }

    pub fn str_char_at(text: &str, index: i32) -> Option<char> {
        if index < 0 { None } else { text.chars().nth(index as usize) }
    }

    pub fn str_slice(text: &str, start: i32, end: i32) -> Result<String, SliceError> {
        if start < 0 || end < start {
            return Err(SliceError);
        }
        let (start, end) = (start as usize, end as usize);
        if end > text.len()
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            return Err(SliceError);
        }
        Ok(text[start..end].to_owned())
    }

    pub fn bytes_slice(buffer: &[u8], start: i32, end: i32) -> Vec<u8> {
        if start < 0 || end < start {
            return Vec::new();
        }
        let (start, end) = (start as usize, end as usize);
        if end > buffer.len() {
            return Vec::new();
        }
        buffer[start..end].to_vec()
    }
}
"#;
