# Neo Astra browser playground (static hosting)

The playground is a static app: `index.html`, the ES modules in `dist/`, and the
compiler WebAssembly artifact. There is no backend, no accounts, and no build
step on the host.

## Deploy

```sh
cd playground-app
npm run build
cp index.html dist/ /path/to/site/        # plus astra_wasm.wasm
```

The site includes `.nojekyll` for GitHub Pages. `index.html` sets a restrictive
Content-Security-Policy: `default-src 'self'`, `object-src 'none'`,
`base-uri 'none'`, and network access only to the same origin and explicit
package registries. There are no analytics or third-party scripts.

## Privacy

Compilation, code generation, and execution are local to the browser. Source
text is never uploaded. The **Resolve packages** action is the only feature
that contacts a remote registry, and it is explicit. Project state is stored in
`localStorage` and can be shared by embedding it in the URL fragment; a shared
link contains the full source, so only share it with people you want to see it.

## Verification

```sh
npm test                 # 35 tests, including URL state, soak summary,
                         # offline samples, output capping, CSP, and bundle checks
node scripts/size.mjs    # gzipped payload budget
```

### Payload budget

Measured on 2026-11-29 with the release compiler artifact
(`target/wasm32-unknown-unknown/release/astra_wasm.wasm`):

- 19 shipped files (HTML + 17 ES modules + Wasm)
- raw: **1.96 MiB**
- gzip level 9: **0.59 MiB (617,309 bytes)** — within the ≤ 5 MiB budget

A debug Wasm artifact measures 6.24 MiB gzipped and must not be published.

### Browser compatibility

Automated checks cover the common compatibility risks (no Node builtins in the
browser bundle, CSP present, no analytics, no third-party scripts, no browser
APIs outside `self`/data/worker sources). Manual spot-checks are still the
release gate for current Chrome, Firefox, Safari, and Edge; this repository does
not run a real-browser automation matrix.
