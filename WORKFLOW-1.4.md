# 1.4 worktree / sync protocol

This worktree is the **1.4 language surfaces** lane. The 1.3 vision-pillar lane
continues in `C:\Projects\Neo Astra` on `master` under another owner.

- Worktree: `C:\Projects\Neo Astra-1.4`
- Branch: `work/1.4-language-surfaces`
- Upstream to sync from: `refs/heads/master` (the 1.3 lane)

## Rules

1. Never edit the 1.3 section of `Docs/todo.md` / `Docs/roadmap.md`, the pillar
   files, or any uncommitted file belonging to the other lane.
2. 1.4 changes stay in this worktree and are committed here.
3. After each language surface is finished and committed, pull the other lane's
   commits into this branch so it stays current:

   ```sh
   git -C "C:\Projects\Neo Astra-1.4" merge refs/heads/master
   ```

   Resolve conflicts conservatively:
   - keep `master`'s 1.3/pillar text and evidence;
   - keep this branch's 1.4 sections and code;
   - for shared files (`compiler-api`, CLI, compiler-client, `Docs/todo.md`,
     `Docs/roadmap.md`, `Docs/state.md`), take both sides' changes rather than
     choosing one whole file.
4. Commit the merge. Do not rebase this branch onto `master`; the merge commits
   are the audit trail of each sync.
5. When 1.4 is complete, the other lane merges everything back:

   ```sh
   git -C "C:\Projects\Neo Astra" merge refs/heads/work/1.4-language-surfaces
   ```

## Status

- [x] Worktree created from `5c06069` (includes the completed 1.2 playground
      work and edition-aware LSP).
- [x] Rust surface implemented and committed (`3d629bc`, `5eebdfc`).
- [x] Synced from `master` after Rust (`bd2192f`, `91fd60f`).
- [x] Go, Lua, Ruby, Java, WebAssembly, and machine-code surfaces implemented.
- [x] Final sync from `master` after all surfaces.
