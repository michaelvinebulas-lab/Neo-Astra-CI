# Security policy

## Supported versions

Security fixes are provided for the current `1.3.x` release line. If you’re using an older version, we may ask you to upgrade before considering a fix for it.

## Report a vulnerability

Please don’t report an unresolved vulnerability in a public issue. Use the repository’s private security advisory process:

1. Open the repository’s **Security** tab.
2. Select **Report a vulnerability**.
3. Include the affected version and host, a minimal reproduction, and the issue’s potential impact.

If you can’t access the advisory process, contact the repository owner through the GitHub profile linked from the repository before sharing details publicly.

## What happens next

We’ll acknowledge your report and investigate it. We’ll let you know whether we’ve confirmed the issue. If we have, we’ll coordinate a fix and release with you. You’ll be credited in the release notes unless you prefer to remain anonymous.

## What’s in scope

- The compiler processes untrusted source code. Please report panics, hangs, or parser crashes caused by malformed input.
- Release archives include SHA-256 checksum files. A mismatch usually means the download is corrupt; it does not, by itself, show that someone replaced the file maliciously.
- A missing feature is not a security issue. However, a feature advertised as working that silently falls back to unsafe behavior may be.