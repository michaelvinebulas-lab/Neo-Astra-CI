//! Dependency-free Ruby prelude embedded in every generated translation unit.
//!
//! The generated programs only need a Ruby interpreter. Everything the
//! emitter relies on (Option/Result wrappers, ordered hash helpers, string and
//! byte helpers, IO, assertions) is defined here so emitted source stays
//! self-contained.

/// Runtime prelude injected at the top of every generated Ruby source file.
pub const PRELUDE: &str = r#"
# ---------------------------------------------------------------------------
# astra_rt: embedded Neo Astra runtime for the Ruby backend first slice.
# Generated code must not be edited by hand.
# ---------------------------------------------------------------------------
module AstraRT
  class AstraError < StandardError; end

  # --- Option wrapper ------------------------------------------------------
  class Option
    attr_reader :value

    def initialize(value = nil, some = false)
      @value = value
      @some = some
    end

    def some?
      @some
    end

    def none?
      !@some
    end

    def unwrap
      raise AstraError, "unwrap called on None" unless @some
      @value
    end

    def self.some(value)
      new(value, true)
    end

    def self.none
      new(nil, false)
    end
  end

  # --- Result wrapper ------------------------------------------------------
  class Result
    attr_reader :value, :error

    def initialize(value = nil, error = nil, ok = true)
      @value = value
      @error = error
      @ok = ok
    end

    def ok?
      @ok
    end

    def err?
      !@ok
    end

    def unwrap
      raise AstraError, "unwrap called on Err" unless @ok
      @value
    end

    def unwrap_err
      raise AstraError, "unwrap_err called on Ok" if @ok
      @error
    end

    def self.ok(value)
      new(value, nil, true)
    end

    def self.err(error)
      new(nil, error, false)
    end
  end

  # --- Ordered hash helpers ------------------------------------------------
  # Ruby hashes preserve insertion order, so no extra container is required.
  # `get`/`insert` report presence explicitly: a stored nil is still present.
  def self.ordered_hash(*pairs)
    Hash[pairs]
  end

  def self.hash_get(hash, key)
    if hash.key?(key)
      Option.some(hash[key])
    else
      Option.none
    end
  end

  def self.hash_insert(hash, key, value)
    previous = hash.key?(key) ? Option.some(hash[key]) : Option.none
    hash[key] = value
    previous
  end

  def self.array_get(array, index)
    if index >= 0 && index < array.length
      Option.some(array[index])
    else
      Option.none
    end
  end

  def self.array_slice(array, first, last)
    return [] if first < 0 || last < first || first > array.length
    upper = last > array.length ? array.length : last
    array[first...upper] || []
  end

  # --- Nominal builtin errors ---------------------------------------------
  # The checker models these as builtin nominal types with a single str
  # payload (`_0`). Keep that shape in Ruby so error patterns can read the
  # same field as the C/Rust backends.
  class SliceError < AstraError
    attr_reader :_0
    def initialize(message)
      @_0 = message
      super(message)
    end
  end

  class ParseIntError < AstraError
    attr_reader :_0
    def initialize(message)
      @_0 = message
      super(message)
    end
  end

  class OverflowError < AstraError
    attr_reader :_0
    def initialize(message)
      @_0 = message
      super(message)
    end
  end

  class ChannelError < AstraError
    attr_reader :_0
    def initialize(message)
      @_0 = message
      super(message)
    end
  end

  class TaskError < AstraError
    attr_reader :_0
    def initialize(message)
      @_0 = message
      super(message)
    end
  end

  # --- String / byte helpers ----------------------------------------------

  def self.str_len(value)
    value.to_s.bytesize
  end

  def self.str_char_count(value)
    value.to_s.each_char.count
  end

  # A UTF-8 boundary is the start of a scalar value (or the end of the
  # string). Byte positions inside a multi-byte scalar are rejected.
  def self.utf8_boundary?(bytes, position)
    return true if position == bytes.length
    return false if position < 0 || position > bytes.length
    (bytes[position] & 0xC0) != 0x80
  end

  def self.slice_error(message)
    Result.err(SliceError.new(message))
  end

  def self.str_slice(value, first, last)
    bytes = value.to_s.bytes
    return slice_error('slice range is out of bounds or reverses its bounds') if first < 0 || last < first || last > bytes.length
    unless utf8_boundary?(bytes, first) && utf8_boundary?(bytes, last)
      return slice_error('slice range splits a UTF-8 scalar value')
    end
    Result.ok(bytes[first...last].pack('C*').force_encoding(Encoding::UTF_8))
  end

  def self.str_byte_at(value, index)
    bytes = value.to_s.bytes
    if index >= 0 && index < bytes.length
      Option.some(bytes[index])
    else
      Option.none
    end
  end

  def self.str_char_at(value, index)
    chars = value.to_s.each_char.to_a
    if index >= 0 && index < chars.length
      Option.some(chars[index])
    else
      Option.none
    end
  end

  def self.str_bytes(value)
    value.to_s.bytes
  end

  # Strict base-10 parse: an optional sign followed by at least one digit,
  # with the i32 range enforced. Ruby's Integer() accepts bases and
  # separators that Astra does not.
  def self.parse_int(value)
    text = value.to_s
    unless /\A[+-]?[0-9]+\z/.match?(text)
      return Result.err(ParseIntError.new("invalid decimal integer: #{text}"))
    end
    number = Integer(text, 10)
    if number < -2_147_483_648 || number > 2_147_483_647
      return Result.err(ParseIntError.new("integer out of i32 range: #{text}"))
    end
    Result.ok(number)
  end

  def self.bytes_new(length)
    Array.new([length, 0].max, 0)
  end

  def self.unwrap_or(value, fallback)
    if value.is_a?(AstraRT::Option)
      value.some? ? value.value : fallback
    elsif value.is_a?(AstraRT::Result)
      value.ok? ? value.value : fallback
    else
      fallback
    end
  end

  # --- Integer helpers -----------------------------------------------------
  # Ruby Integers are arbitrary precision. Wrapping policies are emulated by
  # masking to the inferred bit width; the default width is 64 bits. Signed
  # operations sign-extend the masked two's-complement result.
  def self.mask(bits)
    (1 << bits) - 1
  end

  def self.sign_extend(value, bits)
    sign_bit = 1 << (bits - 1)
    value >= sign_bit ? value - (1 << bits) : value
  end

  # Ruby `/` and `%` floor; Astra truncates toward zero.
  def self.div_trunc(a, b)
    quotient = a / b
    remainder = a % b
    remainder != 0 && ((a < 0) != (b < 0)) ? quotient + 1 : quotient
  end

  def self.rem_trunc(a, b)
    a - div_trunc(a, b) * b
  end

  def self.wrap_add(a, b, bits)
    (a + b) & mask(bits)
  end

  def self.wrap_add_signed(a, b, bits)
    sign_extend(wrap_add(a, b, bits), bits)
  end

  def self.wrap_sub(a, b, bits)
    (a - b) & mask(bits)
  end

  def self.wrap_sub_signed(a, b, bits)
    sign_extend(wrap_sub(a, b, bits), bits)
  end

  def self.wrap_mul(a, b, bits)
    (a * b) & mask(bits)
  end

  def self.wrap_mul_signed(a, b, bits)
    sign_extend(wrap_mul(a, b, bits), bits)
  end

  def self.wrap_div(a, b, bits)
    div_trunc(a, b) & mask(bits)
  end

  def self.wrap_div_signed(a, b, bits)
    minimum = -(1 << (bits - 1))
    # MIN / -1 overflows the width; wrapping arithmetic returns MIN.
    return minimum if a == minimum && b == -1
    sign_extend(wrap_div(a, b, bits), bits)
  end

  # --- IO, assertions and conversion --------------------------------------
  def self.to_s(value)
    case value
    when Result
      value.ok? ? "Ok(#{to_s(value.value)})" : "Err(#{to_s(value.error)})"
    when Option
      value.some? ? "Some(#{to_s(value.value)})" : "None"
    else
      value.to_s
    end
  end

  def self.puts(value)
    Kernel.puts(to_s(value))
  end

  def self.print(value)
    Kernel.print(to_s(value))
  end

  def self.assert_cond(condition, message = "assertion failed")
    raise AstraError, message.to_s unless condition
  end

  def self.abort(message)
    Kernel.abort(message.to_s)
  end

  def self.propagate(result)
    raise AstraError, "propagation requires a Result" unless result.is_a?(Result)
    raise AstraError, to_s(result.error) unless result.ok?
    result.value
  end
end
"#;
