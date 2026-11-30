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
  def self.ordered_hash(*pairs)
    Hash[pairs]
  end

  def self.hash_get(hash, key)
    hash[key]
  end

  def self.hash_insert(hash, key, value)
    hash[key] = value
    hash
  end

  # --- String / byte helpers ----------------------------------------------
  def self.str_len(value)
    value.to_s.length
  end

  def self.str_char_count(value)
    value.to_s.each_char.count
  end

  def self.str_slice(value, first, last)
    value.to_s[first...last]
  end

  def self.str_bytes(value)
    value.to_s.bytes
  end

  def self.parse_int(value)
    Integer(value.to_s)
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
  # masking to the inferred bit width; the default width is 64 bits.
  def self.mask(bits)
    (1 << bits) - 1
  end

  def self.wrap_add(a, b, bits)
    (a + b) & mask(bits)
  end

  def self.wrap_sub(a, b, bits)
    (a - b) & mask(bits)
  end

  def self.wrap_mul(a, b, bits)
    (a * b) & mask(bits)
  end

  def self.wrap_div(a, b, _bits)
    a / b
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

  def self.foreign_call(mod, fun, args)
    raise AstraError, "foreign call #{mod}.#{fun} is unavailable in the Ruby backend"
  end
end
"#;
