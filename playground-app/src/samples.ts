/** Offline sample gallery. Every sample is inline; no network is required. */

import type { ProjectFile } from "./project.js";

export interface Sample {
  readonly name: string;
  readonly description: string;
  readonly files: readonly ProjectFile[];
}

const manifests: readonly ProjectFile[] = [
  {
    path: "core.json",
    text: '{\n  "package": { "name": "playground_sample", "edition": "0.2" }\n}\n',
  },
  {
    path: "build.json",
    text: '{\n  "build": { "defaultTarget": "js" },\n  "math": { "integers": "wrapping" }\n}\n',
  },
];

function source(body: string): readonly ProjectFile[] {
  return [...manifests, { path: "src/main.ns", text: body }];
}

export const SAMPLES: readonly Sample[] = [
  {
    name: "Hello",
    description: "The smallest program.",
    files: source('pub fn main() -> i32 {\n    println("Hello World")\n    return 0\n}\n'),
  },
  {
    name: "Range loop",
    description: "Edition 0.2 ranges in a for loop.",
    files: source(
      'pub fn main() -> i32 {\n    for i in 0..3 {\n        println(i)\n    }\n    return 0\n}\n',
    ),
  },
  {
    name: "Bitwise",
    description: "Edition 0.2 bitwise operators.",
    files: source(
      'pub fn main() -> i32 {\n    let a: i32 = 0b1100\n    let b: i32 = 0b1010\n    println(a & b)\n    println(a | b)\n    return 0\n}\n',
    ),
  },
  {
    name: "If let",
    description: "Edition 0.2 pattern conditional.",
    files: source(
      'pub fn main() -> i32 {\n    if let Some(value) = Some(7) {\n        println(value)\n    }\n    return 0\n}\n',
    ),
  },
  {
    name: "Char",
    description: "Unicode scalar literals.",
    files: source("pub fn main() -> i32 {\n    let c: char = '😀'\n    println(c)\n    return 0\n}\n"),
  },
  {
    name: "Lambda",
    description: "An immediate edition 0.2 lambda.",
    files: source(
      "pub fn main() -> i32 {\n    let value = (fn(x: i32) => x * 2)(21)\n    println(value)\n    return 0\n}\n",
    ),
  },
];
