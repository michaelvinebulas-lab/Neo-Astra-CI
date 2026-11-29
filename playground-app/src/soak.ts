/** Memory-soak summary helpers for the playground's 1,000-compile check. */

export interface SoakSample {
  readonly iteration: number;
  /** Heap usage in bytes, or null when the host does not expose it. */
  readonly usedBytes: number | null;
  readonly durationMs: number;
}

export interface SoakSummary {
  readonly iterations: number;
  readonly failures: number;
  readonly firstUsedBytes: number | null;
  readonly lastUsedBytes: number | null;
  readonly growthBytes: number | null;
  readonly stable: boolean;
  readonly measured: boolean;
}

/**
 * Summarizes soak samples. A run is stable when it completed every iteration
 * and heap growth stayed below `maxGrowthBytes`. Hosts without heap metrics
 * still report completion but are explicitly marked unmeasured.
 */
export function summarizeSoak(
  samples: readonly SoakSample[],
  expectedIterations = 1000,
  maxGrowthBytes = 5 * 1024 * 1024,
): SoakSummary {
  const measured = samples.filter((sample) => sample.usedBytes !== null);
  const first = measured[0]?.usedBytes ?? null;
  const last = measured.at(-1)?.usedBytes ?? null;
  const growthBytes = first !== null && last !== null ? last - first : null;
  const failures = Math.max(0, expectedIterations - samples.length);
  return {
    iterations: samples.length,
    failures,
    firstUsedBytes: first,
    lastUsedBytes: last,
    growthBytes,
    stable:
      failures === 0 && (growthBytes === null || growthBytes <= maxGrowthBytes),
    measured: measured.length > 1,
  };
}
