export function add(a, b) {
  return a + b;
}

export function parse(s) {
  if (s === "bad") throw new Error("bad parse");
  return Number(s);
}
