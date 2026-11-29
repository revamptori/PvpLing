#!/usr/bin/env python3
"""Deterministic `.hmod` source-package builder and validator for PvPLing.

Enforces the exact archive whitelist and manifest rules from Starling's
`crates/horizon-mod-package/src/manifest.rs` (`Package::read` + `source_file`)
and `starling-client/mod-builds/scripts/mod_lib.py` (Compile v2):
- Whitelisted entries ONLY:
  - `horizon-mod.toml`
  - `Cargo.toml`
  - `icon.png` (square 64..=512 px RGBA PNG <= 256 KiB)
  - `LICENSE` and `README.md`
  - `src/**/*.rs`
  - `assets/pvpling/**`
- Rejects `build.rs`, `[features]`, `[build-dependencies]`, git dependencies,
  `docs/`, `tests/`, `scripts/`, `patches/`, `.horizon/`, and `target/`.
"""

from __future__ import annotations

import argparse
import hashlib
import pathlib
import struct
import sys
import tomllib
import zipfile

FIXED_ZIP_TIMESTAMP = (2026, 1, 1, 0, 0, 0)
MAX_ICON_BYTES = 256 * 1024


def validate_png_icon(icon_path: pathlib.Path) -> tuple[int, int]:
    data = icon_path.read_bytes()
    if len(data) > MAX_ICON_BYTES:
        raise ValueError(f"icon.png exceeds {MAX_ICON_BYTES} bytes ({len(data)} bytes)")
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("icon.png does not have a valid PNG signature")
    ihdr_len, chunk_type = struct.unpack(">I4s", data[8:16])
    if chunk_type != b"IHDR" or ihdr_len < 13:
        raise ValueError("icon.png missing valid IHDR header")
    width, height, bit_depth, color_type = struct.unpack(">IIBB", data[16:26])
    if width != height or not (64 <= width <= 512):
        raise ValueError(f"icon.png must be square 64..=512 px (got {width}x{height})")
    if bit_depth != 8 or color_type not in (2, 6):
        raise ValueError(f"icon.png must be 8-bit RGB/RGBA (got depth={bit_depth}, type={color_type})")
    return width, height


def validate_manifests(root: pathlib.Path) -> str:
    mod_manifest = tomllib.loads((root / "horizon-mod.toml").read_text(encoding="utf-8"))
    mod_id = mod_manifest.get("id")
    if mod_id != "pvpling":
        raise ValueError(f"expected id = 'pvpling' in horizon-mod.toml, got {mod_id!r}")
    if mod_manifest.get("api") != "0.2":
        raise ValueError("horizon-mod.toml must declare api = '0.2'")
    if mod_manifest.get("side") != "client":
        raise ValueError("horizon-mod.toml must declare side = 'client'")
    native = mod_manifest.get("native") or {}
    if native.get("game") != "26.3":
        raise ValueError("horizon-mod.toml [native] must target game = '26.3'")
    for key in ("horizon", "mixins"):
        val = native.get(key, "")
        if len(val) != 40 or any(c not in "0123456789abcdef" for c in val):
            raise ValueError(f"horizon-mod.toml [native].{key} must be a 40-hex commit SHA")

    cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    for forbidden in ("features", "build-dependencies", "dev-dependencies"):
        if forbidden in cargo:
            raise ValueError(f"Cargo.toml must not contain [{forbidden}] for Starling Compile v2")
    if "build" in cargo.get("package", {}) or (root / "build.rs").exists():
        raise ValueError("Starling Compile v2 forbids build.rs")
    deps = cargo.get("dependencies", {})
    api_dep = deps.get("horizon-mod-api")
    if api_dep != {"path": ".horizon/sdk/api/crates/horizon-mod-api"}:
        raise ValueError(
            "Cargo.toml horizon-mod-api dependency must be "
            '{ path = ".horizon/sdk/api/crates/horizon-mod-api" }'
        )
    for dep_name, spec in deps.items():
        if isinstance(spec, dict) and "git" in spec:
            raise ValueError(f"Cargo.toml dependency {dep_name!r} uses forbidden git source")
    return mod_id


def collect_whitelisted_files(root: pathlib.Path, mod_id: str) -> list[tuple[str, pathlib.Path]]:
    entries: list[tuple[str, pathlib.Path]] = []
    for top_name in ("horizon-mod.toml", "Cargo.toml", "icon.png", "LICENSE", "README.md"):
        path = root / top_name
        if not path.is_file():
            raise FileNotFoundError(f"required package entry missing: {path}")
        entries.append((top_name, path))

    src_dir = root / "src"
    for rs_file in sorted(src_dir.rglob("*")):
        if rs_file.is_file():
            if rs_file.suffix not in (".rs", ".toml"):
                raise ValueError(f"non-whitelisted file inside src/: {rs_file}")
            rel = rs_file.relative_to(root).as_posix()
            entries.append((rel, rs_file))

    assets_ns_dir = root / "assets" / mod_id
    if assets_ns_dir.is_dir():
        for asset_file in sorted(assets_ns_dir.rglob("*")):
            if asset_file.is_file():
                rel = asset_file.relative_to(root).as_posix()
                entries.append((rel, asset_file))

    return sorted(entries, key=lambda item: item[0])


def build_hmod(root: pathlib.Path, out_path: pathlib.Path) -> tuple[int, str]:
    mod_id = validate_manifests(root)
    validate_png_icon(root / "icon.png")
    entries = collect_whitelisted_files(root, mod_id)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for arcname, src_path in entries:
            info = zipfile.ZipInfo(filename=arcname, date_time=FIXED_ZIP_TIMESTAMP)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            zf.writestr(info, src_path.read_bytes())

    digest = hashlib.sha256(out_path.read_bytes()).hexdigest()
    return len(entries), digest


def main() -> int:
    parser = argparse.ArgumentParser(description="Package PvPLing as a deterministic .hmod archive")
    repo_root = pathlib.Path(__file__).resolve().parent.parent
    parser.add_argument(
        "-o",
        "--output",
        type=pathlib.Path,
        default=repo_root / "pvpling.hmod",
        help="Destination .hmod path (default: ./pvpling.hmod)",
    )
    args = parser.parse_args()
    count, sha256 = build_hmod(repo_root, args.output.resolve())
    size_kib = args.output.stat().st_size / 1024.0
    print(f"Packaged {args.output} ({count} files, {size_kib:.1f} KiB, sha256={sha256})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
