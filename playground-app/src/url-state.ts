/** Shareable playground state, encoded in the URL fragment. */

import type { UiOverrides } from "./settings.js";

export interface SharedFile {
  readonly path: string;
  readonly text: string;
}

export interface SharedState {
  readonly files: readonly SharedFile[];
  readonly overrides: UiOverrides;
  readonly active?: string;
}

function toBase64Url(value: string): string {
  const bytes = new TextEncoder().encode(value);
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  let encoded = btoa(binary).replace(/\+/g, "-").replace(/\//g, "_");
  while (encoded.endsWith("=")) encoded = encoded.slice(0, -1);
  return encoded;
}

function fromBase64Url(value: string): string {
  const padded = value.replace(/-/g, "+").replace(/_/g, "/");
  const base64 = padded + "=".repeat((4 - (padded.length % 4)) % 4);
  const binary = atob(base64);
  const bytes = Uint8Array.from(binary, (character) => character.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

/** Encodes state as `#p=<base64url JSON>`. No data leaves the browser. */
export function encodeSharedState(state: SharedState): string {
  return `#p=${toBase64Url(JSON.stringify(state))}`;
}

/** Decodes a fragment produced by {@link encodeSharedState}, or returns undefined. */
export function decodeSharedState(fragment: string): SharedState | undefined {
  const match = /^#p=([A-Za-z0-9_-]+)$/u.exec(fragment);
  if (match === null) return undefined;
  try {
    const value: unknown = JSON.parse(fromBase64Url(match[1] as string));
    if (typeof value !== "object" || value === null) return undefined;
    const record = value as Record<string, unknown>;
    if (!Array.isArray(record["files"])) return undefined;
    const files: SharedFile[] = [];
    for (const file of record["files"]) {
      if (
        typeof file !== "object" ||
        file === null ||
        typeof (file as Record<string, unknown>)["path"] !== "string" ||
        typeof (file as Record<string, unknown>)["text"] !== "string"
      ) {
        return undefined;
      }
      const item = file as Record<string, unknown>;
      files.push({ path: item["path"] as string, text: item["text"] as string });
    }
    const overrides = record["overrides"];
    if (typeof overrides !== "object" || overrides === null || Array.isArray(overrides)) {
      return undefined;
    }
    const overrideRecord = overrides as Record<string, unknown>;
    const edition = overrideRecord["edition"];
    const target = overrideRecord["target"];
    const mode = overrideRecord["mode"];
    const integerPolicy = overrideRecord["integerPolicy"];
    const editions = new Set(["0.1", "0.2", "auto"]);
    const modes = new Set(["core", "app", "web", "system", "auto"]);
    const policies = new Set(["wrapping", "safe-checked", "arbitrary", "auto"]);
    if (
      typeof edition !== "string" ||
      !editions.has(edition) ||
      typeof target !== "string" ||
      typeof mode !== "string" ||
      !modes.has(mode) ||
      typeof integerPolicy !== "string" ||
      !policies.has(integerPolicy)
    ) {
      return undefined;
    }
    const active = record["active"];
    return {
      files,
      overrides: {
        edition: edition as UiOverrides["edition"],
        target,
        mode: mode as UiOverrides["mode"],
        integerPolicy: integerPolicy as UiOverrides["integerPolicy"],
      },
      ...(typeof active === "string" ? { active } : {}),
    };
  } catch {
    return undefined;
  }
}
