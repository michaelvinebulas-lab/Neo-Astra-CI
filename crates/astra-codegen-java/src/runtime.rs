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
        public int len() { return size(); }
    }

    /** Insertion-ordered map, the Java surface for Astra map types. */
    public static final class AstraMap<K, V> implements Iterable<java.util.Map.Entry<K, V>> {
        private final java.util.LinkedHashMap<K, V> entries = new java.util.LinkedHashMap<K, V>();
        public V insert(K key, V value) { return entries.put(key, value); }
        public AstraOption<V> get(K key) {
            V value = entries.get(key);
            return value == null ? AstraOption.<V>none() : AstraOption.some(value);
        }
        public V remove(K key) { return entries.remove(key); }
        public boolean containsKey(K key) { return entries.containsKey(key); }
        public void clear() { entries.clear(); }
        public int len() { return entries.size(); }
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
    public static byte[] bytes(String value) {
        return value.getBytes(java.nio.charset.StandardCharsets.UTF_8);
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

    public static int len(String value) { return value.codePointCount(0, value.length()); }
    public static int len(AstraList<?> value) { return value.size(); }
    public static int len(AstraMap<?, ?> value) { return value.len(); }
    public static int len(byte[] value) { return value.length; }

    public static String slice(String value, int start, int end) {
        int from = Math.max(0, Math.min(start, value.length()));
        int to = Math.max(from, Math.min(end, value.length()));
        return value.substring(from, to);
    }
    public static <T> AstraList<T> slice(AstraList<T> value, int start, int end) {
        int from = Math.max(0, Math.min(start, value.size()));
        int to = Math.max(from, Math.min(end, value.size()));
        AstraList<T> out = new AstraList<T>();
        for (int i = from; i < to; i++) out.add(value.get(i));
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
    public static int charCount(String value) { return value.codePointCount(0, value.length()); }
    public static byte[] strBytes(String value) {
        return value.getBytes(java.nio.charset.StandardCharsets.UTF_8);
    }
    public static Integer byteAt(byte[] value, int index) { return (int) value[index]; }
    public static String charAt(String value, int index) {
        return String.valueOf(value.charAt(index));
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
    public static int wrappingAdd(int a, int b) { return a + b; }
    public static int wrappingSub(int a, int b) { return a - b; }
    public static int wrappingMul(int a, int b) { return a * b; }

    public static AstraRange range(long start, long end, boolean inclusive) {
        return new AstraRange(start, end, inclusive);
    }

    // ---- end embedded runtime ----
"#;
