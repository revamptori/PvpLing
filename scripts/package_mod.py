#!/usr/bin/env python3
"""Deterministic Sunrise native mod packager and validator for PvPLing (.smod).

Validates `sunrise-mod.toml`, `Cargo.toml`, `icon.png`, and `assets/pvpling/lang/en_us.json`
against Sunrise 0.2 (`sunrise-mod-package`) and Starling Compile v2 (`mod_lib.py` /
`android_native_sdk.py`) rules before writing a byte-reproducible `.smod` ZIP archive.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import sys
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parent.parent
DET_DATE_TIME = (2026, 1, 1, 0, 0, 0)
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
HEX40_RE = re.compile(r"^[0-9a-f]{40}$")
ID_RE = re.compile(r"^[a-z0-9][a-z0-9_]{0,63}$")
ALLOWED_CAPABILITIES = {"registries"}


def fail(msg: str) -> None:
    print(f"error: {msg}", file=sys.stderr)
    sys.exit(1)


def validate_project(root: Path) -> tuple[str, str]:
    manifest_path = root / "sunrise-mod.toml"
    if not manifest_path.is_file():
        fail("missing sunrise-mod.toml")
    manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))

    allowed_top = {
        "id",
        "name",
        "version",
        "description",
        "authors",
        "license",
        "license_url",
        "credits",
        "homepage",
        "issues",
        "api",
        "side",
        "capabilities",
        "namespaces",
        "served_by",
        "dependencies",
        "incompatible",
        "discouraged",
        "load_before",
        "jar",
        "native",
        "runtime",
        "internals",
        "properties",
    }
    extra_top = set(manifest) - allowed_top
    if extra_top:
        fail(f"sunrise-mod.toml has unknown top-level field(s): {sorted(extra_top)}")

    if manifest.get("api", "0.2") != "0.2":
        fail(f"sunrise-mod.toml: api must be '0.2', got {manifest.get('api')!r}")

    mod_id = manifest.get("id", "")
    if not isinstance(mod_id, str) or not ID_RE.fullmatch(mod_id):
        fail(f"sunrise-mod.toml: invalid mod id {mod_id!r}")

    version = manifest.get("version", "")
    if not isinstance(version, str) or not version:
        fail("sunrise-mod.toml: missing version")

    if manifest.get("side") not in ("client", "server", "both"):
        fail(f"sunrise-mod.toml: invalid side {manifest.get('side')!r}")

    caps = manifest.get("capabilities", [])
    if not isinstance(caps, list) or any(c not in ALLOWED_CAPABILITIES for c in caps):
        fail(
            f"sunrise-mod.toml: capabilities {caps!r} contains unsupported entries "
            f"(only {sorted(ALLOWED_CAPABILITIES)} allowed in Sunrise 0.2)"
        )

    native = manifest.get("native")
    if not isinstance(native, dict):
        fail("sunrise-mod.toml: missing [native] table")
    if set(native) - {"game", "sunrise", "mixins"}:
        fail(
            f"sunrise-mod.toml: [native] contains unexpected or mixin tables {sorted(set(native))} "
            "(Compile v2 fast-path requires pure API [native] only)"
        )
    if not isinstance(native.get("game"), str) or not native["game"]:
        fail("sunrise-mod.toml: [native].game is required")
    if not isinstance(native.get("sunrise"), str) or not HEX40_RE.fullmatch(native["sunrise"]):
        fail(f"sunrise-mod.toml: [native].sunrise must be a 40-char commit SHA, got {native.get('sunrise')!r}")

    cargo_path = root / "Cargo.toml"
    if not cargo_path.is_file():
        fail("missing Cargo.toml")
    cargo = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
    if (root / "build.rs").is_file() or (cargo.get("package") or {}).get("build"):
        fail("Cargo.toml / build.rs: build scripts are refused by Starling Compile v2")
    if cargo.get("build-dependencies"):
        fail("Cargo.toml: [build-dependencies] are refused by Starling Compile v2")
    if cargo.get("features"):
        fail("Cargo.toml: [features] are refused by Starling Compile v2")

    deps = cargo.get("dependencies") or {}
    if "sunrise-mod-api" not in deps:
        fail("Cargo.toml: missing `sunrise-mod-api` dependency")

    icon_path = root / "icon.png"
    if not icon_path.is_file() or not icon_path.read_bytes().startswith(PNG_MAGIC):
        fail("icon.png is missing or not a valid PNG")

    lang_path = root / "assets" / mod_id / "lang" / "en_us.json"
    if not lang_path.is_file():
        fail(f"missing localization file {lang_path.relative_to(root)}")
    lang_map = json.loads(lang_path.read_text(encoding="utf-8"))
    if not isinstance(lang_map, dict) or not lang_map:
        fail(f"{lang_path.relative_to(root)} must be a non-empty JSON object")

    lib_rs = root / "src" / "lib.rs"
    if not lib_rs.is_file() or not re.search(
        r"#\[\s*(mod_api\s*::\s*)?sunrise_mod\s*\]", lib_rs.read_text(encoding="utf-8")
    ):
        fail("src/lib.rs must carry #[sunrise_mod] or #[mod_api::sunrise_mod]")

    return mod_id, version


def collect_entries(root: Path) -> list[str]:
    ordered = ["sunrise-mod.toml", "Cargo.toml", "icon.png"]
    extra: list[str] = []
    for opt in ("LICENSE", "README.md"):
        if (root / opt).is_file():
            extra.append(opt)
    for folder in ("assets", "src", "tests"):
        base = root / folder
        if not base.is_dir():
            continue
        for file_path in sorted(p for p in base.rglob("*") if p.is_file()):
            rel = file_path.relative_to(root).as_posix()
            extra.append(rel)
    return ordered + sorted(extra)


def write_deterministic_zip(root: Path, entries: list[str], out_path: Path) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for rel in entries:
            data = (root / rel).read_bytes()
            info = zipfile.ZipInfo(filename=rel, date_time=DET_DATE_TIME)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            zf.writestr(info, data)


def package_digest(path: Path) -> str:
    h = hashlib.sha256()
    with zipfile.ZipFile(path) as zf:
        for name, data in sorted((i.filename, zf.read(i)) for i in zf.infolist() if not i.is_dir()):
            h.update(name.encode("utf-8"))
            h.update(len(data).to_bytes(8, "little"))
            h.update(data)
    return h.hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser(description="Package PvPLing as a deterministic Sunrise .smod archive.")
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        default=ROOT / "pvpling.smod",
        help="Output .smod archive path (default: ./pvpling.smod)",
    )
    parser.add_argument(
        "--also-hnmod",
        action="store_true",
        help="Also write an identical .hnmod sibling archive for direct sunrise-native-mods/ placement",
    )
    args = parser.parse_args()

    mod_id, version = validate_project(ROOT)
    entries = collect_entries(ROOT)
    write_deterministic_zip(ROOT, entries, args.output)

    sha256 = hashlib.sha256(args.output.read_bytes()).hexdigest()
    src_digest = package_digest(args.output)
    print(f"Packaged {mod_id} v{version} -> {args.output} ({len(entries)} files, {args.output.stat().st_size} bytes)")
    print(f"  archive sha256 : {sha256}")
    print(f"  source digest  : {src_digest}")

    if args.also_hnmod:
        hnmod_path = args.output.with_suffix(".hnmod")
        hnmod_path.write_bytes(args.output.read_bytes())
        print(f"  also wrote     : {hnmod_path}")


if __name__ == "__main__":
    main()
