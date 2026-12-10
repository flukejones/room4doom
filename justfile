# Room4Doom recipes — `just <recipe>` (run `just` with no args to list).

default:
	@just --list

# --- one-time setup ---

# Fetch and patch the crates `[patch.crates-io]` points at. Run before the first Cargo command.
setup-vendor:
	sh tools/setup-vendor.sh

# Point git at .githooks/ for pre-commit + pre-push. Run once after clone.
install-hooks:
	chmod +x .githooks/pre-commit .githooks/pre-push
	git config core.hooksPath .githooks
	@echo "git core.hooksPath -> .githooks"
	@echo "  pre-commit: fmt staged Rust (folded in) + tests; demo regression if gameplay/level/math touched"
	@echo "  pre-push:   clippy -D warnings + demo regression"

# --- run ---

# Run the game. Extra args pass through: just run -e 1 -m 5
run *ARGS:
	cargo run --release -- --iwad data/doom1.wad {{ARGS}}

headgasket_openxr := env("HEADGASKET_OPENXR_DIR", home_directory() / "Library/Application Support/Headgasket VR/OpenXR")
xr_loader := env("OPENXR_LOADER", headgasket_openxr / "libopenxr_loader.dylib")
xr_runtime := headgasket_openxr / "headgasket.json"

# Activate the runtime in Headgasket's Settings and start Link/Dash first.
# Override HEADGASKET_OPENXR_DIR to select another installation directory.
vr *ARGS:
	@test -f {{quote(xr_loader)}} || { echo {{quote("OpenXR loader missing: " + xr_loader + ". Activate the runtime in Headgasket Settings.")}} >&2; exit 1; }
	@test -f {{quote(xr_runtime)}} || { echo {{quote("OpenXR manifest missing: " + xr_runtime + ". Activate the runtime in Headgasket Settings.")}} >&2; exit 1; }
	OPENXR_LOADER={{quote(xr_loader)}} \
	XR_RUNTIME_JSON={{quote(xr_runtime)}} \
	cargo run --release --features vr -- --vr --iwad data/doom1.wad {{ARGS}}

# Build the VR binary without running it.
build-vr:
	cargo build --release --features vr

# Run the BSP viewer. Extra args pass through.
bsp-viewer *ARGS:
	cargo run --release -p bsp-viewer -- {{ARGS}}

# Run the voxel viewer. Extra args pass through.
voxel-viewer *ARGS:
	cargo run --release -p voxel-viewer -- {{ARGS}}

# Run the map editor. Extra args pass through: just editor --map E1M1
editor *ARGS:
	cargo run --release -p editor -- --iwad data/doom1.wad {{ARGS}}

# --- fmt / lint / test ---

# rustfmt across the workspace.
fmt:
	cargo fmt --all

# rustfmt --check only (no writes). CI gate.
check-fmt:
	cargo fmt --all -- --check

# Workspace clippy + editor pattern lint, warnings are errors.
lint: lint-editor-patterns
	cargo clippy --workspace --all-targets -- -D warnings

# Grep-based lint for editor and tool UI anti-patterns the compiler can't catch
# (the rules in CODE_REVIEW.md). Fails when a pattern appears outside its allowed home.
lint-editor-patterns:
	#!/usr/bin/env sh
	set -e
	fail=0

	# $1 ripgrep pattern, $2 file glob, $3 exclude regex (or '$^' for none),
	# $4 message, then the paths to search. Fires when a match survives the exclude or rg errors.
	check() {
		pattern=$1 glob=$2 exclude=$3 message=$4
		shift 4
		found=$(rg -n "$pattern" -g "$glob" "$@") && rc=0 || rc=$?
		if [ "$rc" -gt 1 ]; then
			echo "✗ rg failed (exit $rc): $message"
			fail=1
			return
		fi
		hits=$(printf '%s\n' "$found" | grep -vE "$exclude" || true)
		if [ -n "$hits" ]; then
			echo "✗ $message"
			echo "$hits"
			fail=1
		fi
	}

	# UI colours come from the iced::Theme palette; appearance.rs converts canvas bytes, data.rs averages WAD flats.
	check 'Color::from_rgba?8\(|color!\(' '*.rs' '^tools/ui-common/src/appearance\.rs:|^tools/bsp-viewer/src/viewer/data\.rs:' \
		'Iced colour literal — use an iced::Theme palette role' \
		tools/editor tools/ui-common tools/bsp-viewer tools/voxel-viewer

	# Silent Sender::send — drops the worker result with no trace.
	check 'let _ = [^;]*\.send\(' '*.rs' '\$^' \
		'Silent channel send — handle the Err (log::warn!), not let _ = .send()' \
		tools/editor

	# Global deadline registries are forbidden.
	check 'static (mut )?[A-Z0-9_]+: .*Instant' '*.rs' \
		'\$^' \
		'Deadline in static/thread_local — keep deadlines on the state that owns them' \
		tools/editor

	# Inline multi-segment crate:: path outside a use statement. Excludes `use`
	# lines (any visibility: pub, pub(crate), pub(super)) and doc-comment
	# intra-doc links (`///`, `//!`), where a multi-segment path is the idiomatic
	# link form, not a code-site qualifier.
	check 'crate::[a-z_]+::[A-Za-z]' '*.rs' ':[0-9]+:[[:space:]]*(pub(\((crate|super)\))? )?use |:[0-9]+:[[:space:]]*//[/!]' \
		'Inline multi-segment crate:: path — hoist a use import (single-segment crate::/super:: is fine)' \
		tools/editor

	[ "$fail" -eq 0 ] && echo "lint-editor-patterns ok" || { echo "lint-editor-patterns failed (see CODE_REVIEW.md)"; exit 1; }

# Compile-check the workspace.
check:
	cargo check --workspace --message-format=short

# Workspace tests.
test:
	cargo test --workspace

# Demo determinism regression (headless playback vs golden hashes).
# Always builds a fresh release binary first so the run reflects current code.
demo-check:
	cargo build --release -p room4doom
	bash tools/demo-regression.sh

# Demo regression against a fresh debug build (slower playback, dev opt-level).
demo-check-debug:
	cargo build -p room4doom
	BIN="{{justfile_directory()}}/target/debug/room4doom" bash tools/demo-regression.sh

# Rewrite the goldens from the current build. Only correct when the trace
# format changed, never to silence a real desync — see demo-regression.sh.
demo-golden:
	cargo build -p room4doom
	BIN="{{justfile_directory()}}/target/debug/room4doom" bash tools/demo-regression.sh --update

# --- xcode / packaging ---

# Build the macOS .app bundle (Release). Pass CONFIG=Debug to override.
xcode-build CONFIG="Release":
	xcodebuild -project packaging/xcode/room4doom.xcodeproj -scheme room4doom -configuration {{CONFIG}} build

# Archive the macOS .app for distribution into build/room4doom.xcarchive.
xcode-package:
	xcodebuild -project packaging/xcode/room4doom.xcodeproj -scheme room4doom -configuration Release -archivePath build/room4doom.xcarchive archive
