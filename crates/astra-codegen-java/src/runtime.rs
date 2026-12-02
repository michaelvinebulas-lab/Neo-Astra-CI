//! Dependency-free Java runtime embedded in every generated source file.
//!
//! The prelude is inserted inside the generated public class, so all of its
//! members are nested static helpers. Generated programs compile with plain
//! `javac` (Java 21 or newer) and need no classpath entries.

/// Runtime prelude injected into the generated class body.
pub const PRELUDE: &str = r#"
    // ---- embedded Astra runtime: nested helpers, no external dependencies ----

    public static final class AstraUnit {
        public static final AstraUnit INSTANCE = new AstraUnit();
        private AstraUnit() {}
        public String toString() { return "()"; }
    }

    public static final class AstraOption<T> {
        public final boolean present;
        public final T value;
        private AstraOption(boolean present, T value) {
            this.present = present;
            this.value = value;
        }
        public static <T> AstraOption<T> some(T value) { return new AstraOption<T>(true, value); }
        public static <T> AstraOption<T> none() { return new AstraOption<T>(false, null); }
        public boolean isSome() { return present; }
        public boolean isNone() { return !present; }
        public T unwrap() {
            if (!present) throw new IllegalStateException("unwrap of None");
            return value;
        }
        public T unwrapOr(T fallback) { return present ? value : fallback; }
        public String toString() {
            return present ? "Some(" + String.valueOf(value) + ")" : "None";
        }
    }

    public static final class AstraResult<T, E> {
        public final boolean ok;
        public final T value;
        public final E error;
        private AstraResult(boolean ok, T value, E error) {
            this.ok = ok;
            this.value = value;
            this.error = error;
        }
        public static <T, E> AstraResult<T, E> ok(T value) {
            return new AstraResult<T, E>(true, value, null);
        }
        public static <T, E> AstraResult<T, E> err(E error) {
            return new AstraResult<T, E>(false, null, error);
        }
        public boolean isOk() { return ok; }
        public boolean isErr() { return !ok; }
        public T unwrap() {
            if (!ok) throw new IllegalStateException("unwrap of Err: " + String.valueOf(error));
            return value;
        }
        public E errorValue() { return error; }
        public T unwrapOr(T fallback) { return ok ? value : fallback; }
        public String toString() {
            return ok ? "Ok(" + String.valueOf(value) + ")" : "Err(" + String.valueOf(error) + ")";
        }
    }

    public static final class AstraParseIntError {
        public String toString() { return "ParseIntError"; }
    }
    public static final class AstraOverflowError {
        public String toString() { return "OverflowError"; }
    }
    public static final class AstraSliceError {
        public String toString() { return "SliceError"; }
    }
    public static final class AstraChannelError {
        public String toString() { return "ChannelError"; }
    }
    public static final class AstraTaskError {
        public String toString() { return "TaskError"; }
    }

    /** Internal carrier used by the `?` operator in functions with error effects. */
    public static final class AstraPropagate extends RuntimeException {
        public final Object error;
        public AstraPropagate(Object error) {
            super(null, null, false, false);
            this.error = error;
        }
    }

    /** Insertion-ordered list, the Java surface for Astra array types. */
    public static final class AstraList<T> extends java.util.ArrayList<T> {
        public AstraList<T> push(T value) { add(value); return this; }
        public T pop() {
            if (isEmpty()) throw new IllegalStateException("pop of empty list");
            return remove(size() - 1);
        }
        public long len() { return size(); }
        public AstraOption<T> optionGet(long index) {
            if (index < 0 || index >= size()) return AstraOption.none();
            return AstraOption.some(get((int) index));
        }
    }

    /** Insertion-ordered map, the Java surface for Astra map types. */
    public static final class AstraMap<K, V> implements Iterable<java.util.Map.Entry<K, V>> {
        private final java.util.LinkedHashMap<K, V> entries = new java.util.LinkedHashMap<K, V>();
        public AstraOption<V> insert(K key, V value) {
            V previous = entries.put(key, value);
            return previous == null ? AstraOption.<V>none() : AstraOption.some(previous);
        }
        public AstraOption<V> get(K key) {
            V value = entries.get(key);
            return value == null ? AstraOption.<V>none() : AstraOption.some(value);
        }
        public V remove(K key) { return entries.remove(key); }
        public boolean containsKey(K key) { return entries.containsKey(key); }
        public void clear() { entries.clear(); }
        public long len() { return entries.size(); }
        public boolean isEmpty() { return entries.isEmpty(); }
        public java.util.Set<K> keys() { return entries.keySet(); }
        public java.util.Collection<V> values() { return entries.values(); }
        public java.util.Iterator<java.util.Map.Entry<K, V>> iterator() {
            return entries.entrySet().iterator();
        }
        public String toString() { return String.valueOf(entries); }
    }

    public static final class AstraTuple1<A> {
        public final A _0;
        public AstraTuple1(A _0) { this._0 = _0; }
    }
    public static final class AstraTuple2<A, B> {
        public final A _0;
        public final B _1;
        public AstraTuple2(A _0, B _1) { this._0 = _0; this._1 = _1; }
    }
    public static final class AstraTuple3<A, B, C> {
        public final A _0;
        public final B _1;
        public final C _2;
        public AstraTuple3(A _0, B _1, C _2) { this._0 = _0; this._1 = _1; this._2 = _2; }
    }
    public static final class AstraTuple4<A, B, C, D> {
        public final A _0;
        public final B _1;
        public final C _2;
        public final D _3;
        public AstraTuple4(A _0, B _1, C _2, D _3) {
            this._0 = _0; this._1 = _1; this._2 = _2; this._3 = _3;
        }
    }

    public static final class AstraRange {
        public final long start;
        public final long end;
        public final boolean inclusive;
        public AstraRange(long start, long end, boolean inclusive) {
            this.start = start;
            this.end = end;
            this.inclusive = inclusive;
        }
    }

    @SafeVarargs
    public static <T> AstraList<T> list(T... values) {
        AstraList<T> out = new AstraList<T>();
        for (T value : values) out.add(value);
        return out;
    }

    public static byte[] bytes(int... values) {
        byte[] out = new byte[values.length];
        for (int i = 0; i < values.length; i++) out[i] = (byte) values[i];
        return out;
    }
    public static AstraList<Integer> bytes(String value) {
        byte[] raw = value.getBytes(java.nio.charset.StandardCharsets.UTF_8);
        AstraList<Integer> out = new AstraList<Integer>();
        for (byte b : raw) out.add(((int) b) & 0xFF);
        return out;
    }
    public static byte[] bytesNew(int length) { return new byte[length]; }

    public static <T> AstraOption<T> some(T value) { return AstraOption.some(value); }
    public static <T> AstraOption<T> none() { return AstraOption.<T>none(); }
    public static <T, E> AstraResult<T, E> ok(T value) { return AstraResult.ok(value); }
    public static <T, E> AstraResult<T, E> err(E error) { return AstraResult.err(error); }

    public static <T, E> T propagate(AstraResult<T, E> result) {
        if (result.ok) return result.value;
        throw new AstraPropagate(result.error);
    }

    public static void print(Object value) { System.out.print(render(value)); }
    public static void println(Object value) { System.out.println(render(value)); }

    public static String render(Object value) {
        if (value == null) return "null";
        if (value instanceof byte[]) return java.util.Arrays.toString((byte[]) value);
        if (value instanceof Object[]) return java.util.Arrays.toString((Object[]) value);
        if (value instanceof Double) {
            double d = ((Double) value).doubleValue();
            if (Double.isFinite(d) && d == Math.rint(d)) return String.format("%.1f", d);
        }
        if (value instanceof Float) {
            double f = ((Float) value).doubleValue();
            if (Double.isFinite(f) && f == Math.rint(f)) return String.format("%.1f", f);
        }
        return String.valueOf(value);
    }

    public static void assertCond(boolean condition, Object message) {
        if (!condition) throw new AssertionError(String.valueOf(message));
    }
    public static Object panic(Object message) {
        throw new RuntimeException(String.valueOf(message));
    }
    public static Object abort(Object message) {
        println(message);
        System.exit(1);
        return null;
    }
    public static void exit(Object code) {
        if (code instanceof Number) System.exit(((Number) code).intValue());
    }

    // Builtin return shapes mirror the checker: len/char_count are `usize`
    // (a Java long), byte_at/char_at are `Option`, and string slicing is
    // fallible (`Result<String, SliceError>`).
    public static long len(String value) { return value.codePointCount(0, value.length()); }
    public static long len(AstraList<?> value) { return value.size(); }
    public static long len(AstraMap<?, ?> value) { return value.len(); }
    public static long len(byte[] value) { return value.length; }
    public static boolean isEmpty(String value) { return value.isEmpty(); }
    public static boolean isEmpty(byte[] value) { return value.length == 0; }

    private static boolean utf8Boundary(String value, long index) {
        if (index < 0 || index > value.length()) return false;
        if (index == 0 || index == value.length()) return true;
        return !Character.isLowSurrogate(value.charAt((int) index));
    }

    public static AstraResult<String, AstraSliceError> slice(String value, long start, long end) {
        if (start < 0 || end < start || end > value.length()
                || !utf8Boundary(value, start) || !utf8Boundary(value, end)) {
            return AstraResult.err(new AstraSliceError());
        }
        return AstraResult.ok(value.substring((int) start, (int) end));
    }
    public static byte[] slice(byte[] value, long start, long end) {
        if (start < 0 || end < start || end > value.length) return new byte[0];
        return java.util.Arrays.copyOfRange(value, (int) start, (int) end);
    }
    public static <T> AstraList<T> slice(AstraList<T> value, long start, long end) {
        long from = Math.max(0, Math.min(start, value.size()));
        long to = Math.max(from, Math.min(end, value.size()));
        AstraList<T> out = new AstraList<T>();
        for (long i = from; i < to; i++) out.add(value.get((int) i));
        return out;
    }

    public static AstraList<String> chars(String value) {
        AstraList<String> out = new AstraList<String>();
        for (int i = 0; i < value.length();) {
            int cp = value.codePointAt(i);
            out.add(new String(Character.toChars(cp)));
            i += Character.charCount(cp);
        }
        return out;
    }
    public static long charCount(String value) { return value.codePointCount(0, value.length()); }
    public static byte[] strBytes(String value) {
        return value.getBytes(java.nio.charset.StandardCharsets.UTF_8);
    }
    public static AstraOption<Integer> byteAt(byte[] value, long index) {
        if (index < 0 || index >= value.length) return AstraOption.none();
        return AstraOption.some(((int) value[(int) index]) & 0xFF);
    }
    public static AstraOption<Integer> byteAt(String value, long index) {
        byte[] bytes = value.getBytes(java.nio.charset.StandardCharsets.UTF_8);
        return byteAt(bytes, index);
    }
    public static AstraOption<String> charAt(String value, long index) {
        if (index < 0 || index >= value.length() || !utf8Boundary(value, index)) {
            return AstraOption.none();
        }
        int cp = value.codePointAt((int) index);
        return AstraOption.some(new String(Character.toChars(cp)));
    }
    public static AstraResult<Integer, AstraParseIntError> parseInt(String value) {
        try {
            return AstraResult.ok(Integer.valueOf(value.trim()));
        } catch (NumberFormatException error) {
            return AstraResult.err(new AstraParseIntError());
        }
    }

    public static <T> T index(AstraList<T> value, int i) { return value.get(i); }
    public static byte index(byte[] value, int i) { return value[i]; }
    public static <K, V> V index(AstraMap<K, V> value, K key) { return value.get(key).unwrapOr(null); }
    public static <T> void setIndex(AstraList<T> value, int i, T item) { value.set(i, item); }
    public static void setIndex(byte[] value, int i, int item) { value[i] = (byte) item; }
    public static <K, V> void setIndex(AstraMap<K, V> value, K key, V item) { value.insert(key, item); }

    // Checked helpers return `Result<T, OverflowError>`; wrapping helpers
    // return T. Byte/short variants restore the narrow Java type after the
    // language's int promotion, matching the checker's signature.
    public static AstraResult<Integer, AstraOverflowError> checkedAdd(int a, int b) {
        long result = (long) a + (long) b;
        if (result < Integer.MIN_VALUE || result > Integer.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((int) result);
    }
    public static AstraResult<Integer, AstraOverflowError> checkedSub(int a, int b) {
        long result = (long) a - (long) b;
        if (result < Integer.MIN_VALUE || result > Integer.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((int) result);
    }
    public static AstraResult<Integer, AstraOverflowError> checkedMul(int a, int b) {
        long result = (long) a * (long) b;
        if (result < Integer.MIN_VALUE || result > Integer.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((int) result);
    }
    public static AstraResult<Integer, AstraOverflowError> checkedDiv(int a, int b) {
        if (b == 0 || (a == Integer.MIN_VALUE && b == -1)) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok(a / b);
    }
    public static AstraResult<Long, AstraOverflowError> checkedAdd(long a, long b) {
        try { return AstraResult.ok(Math.addExact(a, b)); }
        catch (ArithmeticException error) { return AstraResult.err(new AstraOverflowError()); }
    }
    public static AstraResult<Long, AstraOverflowError> checkedSub(long a, long b) {
        try { return AstraResult.ok(Math.subtractExact(a, b)); }
        catch (ArithmeticException error) { return AstraResult.err(new AstraOverflowError()); }
    }
    public static AstraResult<Long, AstraOverflowError> checkedMul(long a, long b) {
        try { return AstraResult.ok(Math.multiplyExact(a, b)); }
        catch (ArithmeticException error) { return AstraResult.err(new AstraOverflowError()); }
    }
    public static AstraResult<Long, AstraOverflowError> checkedDiv(long a, long b) {
        if (b == 0 || (a == Long.MIN_VALUE && b == -1)) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok(a / b);
    }
    public static AstraResult<Byte, AstraOverflowError> checkedAdd(byte a, byte b) {
        int result = (int) a + (int) b;
        if (result < Byte.MIN_VALUE || result > Byte.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((byte) result);
    }
    public static AstraResult<Byte, AstraOverflowError> checkedSub(byte a, byte b) {
        int result = (int) a - (int) b;
        if (result < Byte.MIN_VALUE || result > Byte.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((byte) result);
    }
    public static AstraResult<Byte, AstraOverflowError> checkedMul(byte a, byte b) {
        int result = (int) a * (int) b;
        if (result < Byte.MIN_VALUE || result > Byte.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((byte) result);
    }
    public static AstraResult<Byte, AstraOverflowError> checkedDiv(byte a, byte b) {
        if (b == 0) return AstraResult.err(new AstraOverflowError());
        int result = (int) a / (int) b;
        if (result < Byte.MIN_VALUE || result > Byte.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((byte) result);
    }
    public static AstraResult<Short, AstraOverflowError> checkedAdd(short a, short b) {
        int result = (int) a + (int) b;
        if (result < Short.MIN_VALUE || result > Short.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((short) result);
    }
    public static AstraResult<Short, AstraOverflowError> checkedSub(short a, short b) {
        int result = (int) a - (int) b;
        if (result < Short.MIN_VALUE || result > Short.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((short) result);
    }
    public static AstraResult<Short, AstraOverflowError> checkedMul(short a, short b) {
        int result = (int) a * (int) b;
        if (result < Short.MIN_VALUE || result > Short.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((short) result);
    }
    public static AstraResult<Short, AstraOverflowError> checkedDiv(short a, short b) {
        if (b == 0) return AstraResult.err(new AstraOverflowError());
        int result = (int) a / (int) b;
        if (result < Short.MIN_VALUE || result > Short.MAX_VALUE) {
            return AstraResult.err(new AstraOverflowError());
        }
        return AstraResult.ok((short) result);
    }
    public static int wrappingAdd(int a, int b) { return a + b; }
    public static int wrappingSub(int a, int b) { return a - b; }
    public static int wrappingMul(int a, int b) { return a * b; }
    public static int wrappingDiv(int a, int b) { return b == 0 ? 0 : a / b; }
    public static long wrappingAdd(long a, long b) { return a + b; }
    public static long wrappingSub(long a, long b) { return a - b; }
    public static long wrappingMul(long a, long b) { return a * b; }
    public static long wrappingDiv(long a, long b) { return b == 0 ? 0L : a / b; }
    public static byte wrappingAdd(byte a, byte b) { return (byte) (a + b); }
    public static byte wrappingSub(byte a, byte b) { return (byte) (a - b); }
    public static byte wrappingMul(byte a, byte b) { return (byte) (a * b); }
    public static byte wrappingDiv(byte a, byte b) { return b == 0 ? 0 : (byte) (a / b); }
    public static short wrappingAdd(short a, short b) { return (short) (a + b); }
    public static short wrappingSub(short a, short b) { return (short) (a - b); }
    public static short wrappingMul(short a, short b) { return (short) (a * b); }
    public static short wrappingDiv(short a, short b) { return b == 0 ? 0 : (short) (a / b); }

    public static AstraRange range(long start, long end, boolean inclusive) {
        return new AstraRange(start, end, inclusive);
    }

    // ---- end embedded runtime ----
"#;
