//! Central validation/escaping for identifiers derived from untrusted IR.
//!
//! Codegen text is assembled by string concatenation, so any name coming from
//! the serialized module must be reduced to a plain JavaScript identifier
//! before it reaches generated source. `jsName` is that single boundary: a
//! name that is a usable, non-reserved identifier is returned unchanged; every
//! other name is *encoded* into an injective `$astra_<hex>_` identifier. The
//! encoding is deliberately one-to-one so distinct IR names can never collapse
//! onto the same generated binding (and a raw name that happens to look like
//! an encoded name is encoded again, keeping the mapping collision-free).

/** ECMAScript reserved words (including future-reserved words). */
export const JS_RESERVED = new Set([
  "await",
  "break",
  "case",
  "catch",
  "class",
  "const",
  "continue",
  "debugger",
  "default",
  "delete",
  "do",
  "else",
  "enum",
  "export",
  "extends",
  "false",
  "finally",
  "for",
  "function",
  "if",
  "implements",
  "import",
  "in",
  "instanceof",
  "interface",
  "let",
  "new",
  "null",
  "package",
  "private",
  "protected",
  "public",
  "return",
  "static",
  "super",
  "switch",
  "this",
  "throw",
  "true",
  "try",
  "typeof",
  "undefined",
  "var",
  "void",
  "while",
  "with",
  "yield",
]);

/** Plain ASCII identifier shape accepted for generated bindings. */
export const IDENTIFIER = /^[A-Za-z_$][A-Za-z0-9_$]*$/;

/** Prefix reserved for the injective encoding of unsafe names. */
export const ENCODED_NAME_PREFIX = "$astra_";

export { RUNTIME_RESERVED };

/** Identifier-like names owned by the generated runtime, not by user IR. */
const RUNTIME_RESERVED = new Set([
  "$Dyn",
  "AstraTask",
  "AstraChannel",
  "ParseIntError",
  "SliceError",
  "TaskError",
  "ChannelError",
  "OverflowError",
  "ScriptError",
]);

/**
 * True when `name` can be emitted verbatim as a user binding.
 *
 * `$`-prefixed names are reserved for the generated runtime helpers, so a user
 * name starting with `$` is encoded rather than allowed to shadow (`$panic`,
 * `$write`, ...) or collide with an encoded name.
 */
export function isSafeJsIdentifier(name: string): boolean {
  return (
    IDENTIFIER.test(name) &&
    !JS_RESERVED.has(name) &&
    !name.startsWith(ENCODED_NAME_PREFIX) &&
    !name.startsWith("$") &&
    !RUNTIME_RESERVED.has(name)
  );
}

/**
 * Encodes an arbitrary string as a single valid, collision-free identifier.
 * Each code point becomes its lowercase hex value followed by `_`, which is
 * injective over all UTF-16 strings and keeps the result ASCII-only.
 */
export function encodeJsName(name: string): string {
  let encoded = ENCODED_NAME_PREFIX;
  for (const character of name) {
    encoded += `${(character.codePointAt(0) as number).toString(16)}_`;
  }
  return encoded;
}

/**
 * The central escaping boundary for every name derived from serialized IR.
 * Never returns text that can break out of an identifier position.
 */
export function jsName(name: string): string {
  return isSafeJsIdentifier(name) ? name : encodeJsName(name);
}

/**
 * Renders a *type* name in a TypeScript annotation. Runtime-declared nominal
 * types are already identifiers in the embedded prelude, so they must stay
 * verbatim even though `jsName` encodes them to protect value bindings.
 */
export function jsTypeName(name: string): string {
  return IDENTIFIER.test(name) && RUNTIME_RESERVED.has(name) ? name : jsName(name);
}

/**
 * Allocates fresh bindings with collision-free numeric suffixes.
 *
 * Used for names the generator invents (script import aliases, temporaries)
 * so a user name or an earlier alias can never capture the same binding.
 */
export class FreshNames {
  readonly #used = new Set<string>();

  constructor(reserved: Iterable<string> = []) {
    for (const name of reserved) this.#used.add(name);
  }

  /** Returns `prefix` or the first unused `prefix$N` variant. */
  fresh(prefix: string): string {
    let candidate = prefix;
    for (let suffix = 1; this.#used.has(candidate); suffix += 1) {
      candidate = `${prefix}$${suffix}`;
    }
    this.#used.add(candidate);
    return candidate;
  }

  /** Reserves a name that was emitted through a different path. */
  reserve(name: string): void {
    this.#used.add(name);
  }

  /** Checks whether a name has already been handed out or reserved. */
  has(name: string): boolean {
    return this.#used.has(name);
  }
}
