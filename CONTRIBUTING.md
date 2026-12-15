# Contributing to Oxide Browser

Thank you for contributing! This guide covers our workflow, coding standards, and how to submit changes.

---

## 🚀 Getting Started

### 1. Fork & Clone
```bash
# Fork on GitHub, then:
git clone https://github.com/YOUR_USERNAME/oxide.git
cd oxide

# Add upstream remote
git remote add upstream https://github.com/your-org/oxide.git
```

### 2. Set Up Development Environment
```bash
# Install Rust toolchain
rustup update stable
rustup component add rustfmt clippy

# Install cargo-watch for auto-rebuild (optional)
cargo install cargo-watch

# Verify build
cargo build --bin oxide
```

### 3. Create a Branch
```bash
git checkout -b feature/your-feature-name
# or
git checkout -b fix/issue-description
# or
git checkout -b docs/update-readme
```

---

## 📝 Commit Guidelines

### Conventional Commits Format
```
<type>(<scope>): <subject>

<body>

<footer>
```

### Types
| Type | Description |
|------|-------------|
| `feat` | New feature |
| `fix` | Bug fix |
| `docs` | Documentation only |
| `style` | Formatting, missing semicolons, etc. |
| `refactor` | Code restructuring |
| `perf` | Performance improvement |
| `test` | Adding/updating tests |
| `chore` | Maintenance, deps, build config |
| `ci` | CI/CD changes |

### Scopes
- `core` — oxide-core crate
- `shell` — oxide-shell crate (window, IPC, hotkeys)
- `cef` — oxide-engine-cef crate
- `webview` — oxide-webview (HTML/CSS/JS)
- `ipc` — oxide-ipc crate
- `privacy` — oxide-privacy crate (adblock, vault, sync)
- `ai` — oxide-ai crate
- `deps` — Dependencies/Cargo.toml
- `config` — Configuration system

### Examples
```bash
# Feature
git commit -m 'feat(privacy): implement ad blocker with EasyList integration'

# Bug fix
git commit -m 'fix(shell): resolve WebView2 DPI blur on high-DPI displays'

# Documentation
git commit -m 'docs(readme): add CSS theming guide and keyboard shortcuts'

# Refactor
git commit -m 'refactor(ipc): simplify channel architecture with async_trait'

# Dependency update
git commit -m 'chore(deps): update wry to 0.38, tokio to 1.38'
```

### Commit Message Rules
- **Subject**: ≤ 50 chars, imperative mood ("add" not "added")
- **Body**: Wrap at 72 chars, explain *why* not *what*
- **Footer**: Reference issues (`Fixes #123`, `Closes #456`)

---

## 🔍 Code Standards

### Rust (enforced by CI)
```bash
# Format
cargo fmt --all

# Lint
cargo clippy --workspace -- -D warnings

# Test
cargo test --workspace
```

### JavaScript (webview)
- ES Modules (`type="module"`)
- No frameworks — vanilla JS only
- JSDoc comments for public functions
- `const`/`let` only, no `var`

### CSS
- Custom properties for all colors/spacing
- Mobile-first not needed (desktop only)
- BEM-ish class naming: `.component__element--modifier`
- No `!important` unless absolutely necessary

### Git Hygiene
- **One logical change per commit**
- **No fixup/squash commits** in PR (rebase instead)
- **Signed commits** recommended: `git commit -S`

---

## 🧪 Testing Checklist

Before submitting a PR, verify:

- [ ] `cargo fmt --all --check` passes
- [ ] `cargo clippy --workspace -- -D warnings` passes
- [ ] `cargo test --workspace` passes
- [ ] Browser launches: `cargo run --bin oxide`
- [ ] UI renders correctly (tabs, address bar, sidebar)
- [ ] IPC commands work (navigation, tab creation)
- [ ] No console errors in DevTools
- [ ] New code has tests (unit or integration)

---

## 📤 Pull Request Process

### 1. Push Your Branch
```bash
git push origin feature/your-feature-name
```

### 2. Open PR on GitHub
- **Base**: `main` (or `develop` if using gitflow)
- **Title**: Match commit subject (e.g., `feat(privacy): ad blocker`)
- **Description**: Use the PR template (see below)

### 3. PR Template
```markdown
## Summary
Brief description of changes.

## Type
- [ ] Feature
- [ ] Bug Fix
- [ ] Documentation
- [ ] Refactor
- [ ] Performance
- [ ] Test

## Changes
- Detailed list of changes
- Files modified

## Testing
- [ ] Unit tests pass
- [ ] Integration tests pass
- [ ] Manual testing done (describe)
- [ ] Screenshots (if UI changes)

## Checklist
- [ ] Conventional commits used
- [ ] Code formatted (`cargo fmt`)
- [ ] Linting passes (`cargo clippy`)
- [ ] Documentation updated
- [ ] CHANGELOG.md updated (if applicable)

## Related Issues
Fixes #123
Closes #456
```

### 4. Review Process
- At least **1 approval** required
- All CI checks must pass
- Resolve all review comments
- Squash/merge by maintainer

---

## 🏷 Release Process

### Versioning (SemVer)
- `MAJOR` — Breaking changes
- `MINOR` — New features (backward compatible)
- `PATCH` — Bug fixes

### Release Steps (Maintainers)
```bash
# 1. Update version in Cargo.toml workspace
# 2. Update CHANGELOG.md
# 3. Tag release
git tag -s v0.2.0 -m "Release v0.2.0"
git push origin v0.2.0

# 4. CI builds artifacts (MSI, ZIP)
# 5. Create GitHub Release with artifacts
# 6. Announce
```

---

## 🐛 Reporting Issues

### Bug Report Template
```markdown
## Description
Clear description of the bug.

## Steps to Reproduce
1. Step one
2. Step two
3. Step three

## Expected Behavior
What should happen.

## Actual Behavior
What actually happens.

## Environment
- OS: Windows 11 / Linux / macOS
- Rust version: `rustc --version`
- Oxide version: `oxide --version` or commit hash
- Display scaling: 100% / 125% / 150% / etc.

## Logs
```
Paste relevant logs (RUST_LOG=debug cargo run)
```

## Screenshots
If applicable.
```

### Feature Request Template
```markdown
## Problem
What problem does this solve?

## Proposed Solution
Describe the feature.

## Alternatives Considered
Other approaches.

## Additional Context
Screenshots, mockups, references.
```

---

## 💬 Communication

- **GitHub Discussions** — General questions, ideas
- **GitHub Issues** — Bugs, feature requests
- **Discord** — Real-time chat (link in repo description)

---

## 📜 Code of Conduct

By participating, you agree to our [Code of Conduct](CODE_OF_CONDUCT.md). Be respectful, inclusive, and constructive.

---

## 📄 License

By contributing, you agree your contributions will be licensed under the project's dual **MIT OR Apache-2.0** license.