#!/usr/bin/env bash
# Packaging gate: manifests, release scripts, version pins and checksum
# tooling. Runs locally and in CI (packaging.yml). It never builds an
# installer — target-OS builds live on their own runners; see
# docs/PHASE_3_DESKTOP_PACKAGING.md for the reproduce steps.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

failures=0
fail() { printf 'FAIL: %s\n' "$*" >&2; failures=$((failures + 1)); }
ok() { printf 'ok: %s\n' "$*"; }

need() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "missing dependency: $1" >&2
    exit 1
  }
}
need python3
python3 -c 'import yaml' 2>/dev/null || {
  echo "missing PyYAML: pip install pyyaml (CI installs python3-yaml)" >&2
  exit 1
}

version="$(python3 -c 'import tomllib;print(tomllib.load(open("Cargo.toml","rb"))["workspace"]["package"]["version"])')"
app_id="$(python3 -c 'import json;print(json.load(open("crates/desktop/tauri.conf.json"))["identifier"])')"
tauri_version="$(python3 -c 'import json;print(json.load(open("crates/desktop/tauri.conf.json"))["version"])')"

sha_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}
sha_verify() {
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$1" && sha256sum -c SHA256SUMS)
  else
    (cd "$1" && shasum -a 256 -c SHA256SUMS)
  fi
}

# 1. Shell syntax: packaging scripts, release scripts, PKGBUILD + install hook.
while IFS= read -r script; do
  if bash -n "$script"; then
    ok "bash -n $script"
  else
    fail "bash -n $script"
  fi
done <<'EOF'
packaging/linux/build-deb.sh
packaging/linux/build-appimage.sh
packaging/linux/build-release.sh
packaging/linux/stage-ffmpeg.sh
packaging/macos/build-dmg.sh
packaging/macos/stage-ffmpeg.sh
packaging/linux/arch/PKGBUILD
packaging/linux/arch/openmirror.install
scripts/generate-checksums.sh
scripts/publish-release.sh
scripts/release-gate.sh
scripts/stage-release-resources.sh
scripts/update-winget-manifest.sh
EOF

# 2. YAML parses: flatpak + winget manifests, workflows, composite action.
yaml_files=(
  packaging/linux/flatpak/dev.openmirror.desktop.yml
  packaging/windows/dev.openmirror.OpenMirror.yaml
  .github/actions/linux-deps/action.yml
)
while IFS= read -r workflow; do
  yaml_files+=("$workflow")
done < <(find .github/workflows -maxdepth 1 -name '*.yml' | sort)
if python3 - "${yaml_files[@]}" <<'PY'
import sys
import yaml

for path in sys.argv[1:]:
    with open(path) as handle:
        yaml.safe_load(handle)
PY
then
  ok "YAML parses (${#yaml_files[@]} files)"
else
  fail "YAML parse"
fi

# 1b. Scripts documented as directly executable keep their executable bit.
for script in \
  android-server/build-apk.sh \
  android-server/gradlew \
  packaging/linux/build-deb.sh \
  packaging/linux/build-appimage.sh \
  packaging/linux/build-release.sh \
  packaging/linux/stage-ffmpeg.sh \
  packaging/macos/build-dmg.sh \
  packaging/macos/stage-ffmpeg.sh \
  scripts/generate-checksums.sh \
  scripts/publish-release.sh \
  scripts/release-gate.sh \
  scripts/stage-release-resources.sh; do
  if [[ -x "$script" ]]; then
    ok "executable $script"
  else
    fail "not executable: $script"
  fi
done

# 3. Flatpak manifest: id matches the app, every source path exists.
if python3 - "$app_id" <<'PY'
import os
import sys
import yaml

manifest = "packaging/linux/flatpak/dev.openmirror.desktop.yml"
data = yaml.safe_load(open(manifest))
assert data["id"] == sys.argv[1], (
    f"flatpak id {data['id']} != tauri identifier {sys.argv[1]}"
)
base = os.path.dirname(manifest)
repo_root = os.path.normpath(os.path.join(base, "..", "..", ".."))
release_root = os.path.normpath(
    os.path.join(repo_root, "crates", "desktop", "release-resources")
)
for module in data["modules"]:
    for source in module.get("sources", []):
        if "path" not in source:
            continue
        path = os.path.normpath(os.path.join(base, source["path"]))
        # The binary is produced by the documented build step before
        # flatpak-builder runs; it must resolve to the repo-root target dir.
        if path == os.path.normpath(
            os.path.join(repo_root, "target/release/openmirror-desktop")
        ):
            continue
        # Release resources (signed APK + staged FFmpeg libs) are generated
        # by scripts/stage-release-resources.sh and stage-ffmpeg.sh.
        if path == release_root or path.startswith(release_root + os.sep):
            continue
        assert os.path.exists(path), (
            f"flatpak source missing: {source['path']} -> {path}"
        )
PY
then
  ok "flatpak manifest"
else
  fail "flatpak manifest"
fi

# 3b. Release P0 wiring: signed APK staging, dynamic FFmpeg build/smoke,
# per-OS release scripts and draft release workflow.
if python3 - <<'PY'
import json
import yaml

cfg = json.load(open("crates/desktop/tauri.release.conf.json"))
resources = cfg["bundle"]["resources"]
assert resources["release-resources/android/server-apk.apk"] == "android/server-apk.apk"
depends = cfg["bundle"]["linux"]["deb"]["depends"]
assert "ffmpeg" in depends
assert "libasound2 | libasound2t64" in depends

commands = open("crates/desktop/src/commands/mod.rs").read()
assert 'pub const BUNDLED_APK_REL: &str = "android/server-apk.apk";' in commands

workflow_text = open(".github/workflows/release.yml").read()
workflow = yaml.safe_load(workflow_text)
jobs = workflow["jobs"]
assert {"android-apk", "build", "publish"} <= set(jobs)
assert "signed-release-apk" in workflow_text
publish_runs = [
    step.get("run", "")
    for step in jobs["publish"]["steps"]
    if isinstance(step, dict)
]
assert all("release-gate" not in run for run in publish_runs)
publish_script = open("scripts/publish-release.sh").read()
assert "scripts/release-gate.sh" in publish_script
assert "gh release edit" in publish_script and "--draft=false" in publish_script
assert "docs/RELEASE_GATE.md" in open("scripts/release-gate.sh").read()
assert "scripts/stage-release-resources.sh" in workflow_text
assert "pattern: release-*" in workflow_text
assert "scripts/generate-checksums.sh dist" in workflow_text
assert "--draft" in workflow_text
for secret in (
    "OPENMIRROR_ANDROID_KEYSTORE_BASE64",
    "OPENMIRROR_ANDROID_KEYSTORE_PASSWORD",
    "OPENMIRROR_ANDROID_KEY_ALIAS",
    "OPENMIRROR_ANDROID_KEY_PASSWORD",
):
    assert secret in workflow_text, f"release workflow missing secret {secret}"
platforms = {
    entry["platform"]
    for entry in jobs["build"]["strategy"]["matrix"]["include"]
}
assert "ubuntu-22.04" in platforms
assert "windows-latest" in platforms
assert any(p.startswith("macos") for p in platforms)

checks = {
    "android-server/build-apk.sh": [
        "assembleRelease",
        "apksigner",
        "verify --verbose",
    ],
    "android-server/server-apk/build.gradle.kts": [
        "OPENMIRROR_ANDROID_KEYSTORE",
        "signingConfigs.create(\"release\")",
        "proguard-rules.pro",
    ],
    "android-server/server-apk/proguard-rules.pro": [
        "-dontwarn javax.crypto.spec.ChaCha20ParameterSpec",
    ],
    "scripts/stage-release-resources.sh": [
        "crates/desktop/release-resources/android",
        "server-apk.apk",
    ],
    "packaging/linux/build-release.sh": [
        '--features "gpu,ffmpeg"',
        "--no-bundle",
        "--release-smoke",
        "tauri.release.conf.json",
        "tauri.release.gen.json",
        "stage-ffmpeg.sh",
        "$ORIGIN/../lib/OpenMirror/ffmpeg",
        "libavcodec.so",
        "ffmpeg",
    ],
    "packaging/linux/build-deb.sh": [
        "ffmpeg",
        "libasound2 | libasound2t64",
        "patchelf",
        "stage-ffmpeg.sh",
        "android/server-apk.apk",
    ],
    "packaging/linux/build-appimage.sh": [
        "APP_ID=\"dev.openmirror.desktop\"",
        "stage-ffmpeg.sh",
        "server-apk.apk",
        "${APP_ID}.png",
    ],
    "packaging/linux/stage-ffmpeg.sh": [
        "libavcodec.so",
        "libswscale.so",
    ],
    "packaging/macos/build-dmg.sh": [
        '--features "gpu,ffmpeg"',
        "--release-smoke",
        "stage-ffmpeg.sh",
        "bundle.macOS.frameworks",
        "--bundles dmg",
    ],
    "packaging/macos/stage-ffmpeg.sh": [
        "@rpath",
        "@loader_path",
        "install_name_tool",
        "codesign",
    ],
    "packaging/windows/build-release.ps1": [
        '--features "gpu,ffmpeg"',
        "--release-smoke",
        "vcpkg",
        "msiexec",
        "/S /D=",
        r"android\server-apk.apk",
    ],
    "packaging/linux/arch/PKGBUILD": [
        "'ffmpeg'",
        "server-apk.apk",
        "OPENMIRROR_RELEASE_APK",
    ],
    "packaging/linux/flatpak/dev.openmirror.desktop.yml": [
        "server-apk.apk",
        "/app/lib/OpenMirror/android/server-apk.apk",
        "ffmpeg/*.so*",
    ],
    ".github/actions/linux-deps/action.yml": [
        "pkg-config",
        "libasound2-dev",
        "libxdo-dev",
        "libavcodec-dev",
        "librsvg2-bin",
        "patchelf",
    ],
}
for path, needles in checks.items():
    text = open(path).read()
    for needle in needles:
        assert needle in text, f"{path}: missing {needle!r}"
# macOS stock Bash is 3.2: no associative arrays in macOS scripts.
assert "declare -A" not in open("packaging/macos/stage-ffmpeg.sh").read()
PY
then
  ok "release packaging wiring (signed APK, FFmpeg, smoke, workflow)"
else
  fail "release packaging wiring (signed APK, FFmpeg, smoke, workflow)"
fi

# 4. udev rules stay seat-scoped: uaccess only, never world-writable.
rules=packaging/linux/udev/51-openmirror-android.rules
if grep -Eq '0666' "$rules"; then
  fail "udev: world-writable 0666 rule"
else
  ok "udev: no 0666"
fi
unscoped="$(grep -E '^[^#]*SUBSYSTEM=="usb"' "$rules" | grep -v 'TAG+="uaccess"' || true)"
if [[ -z "$unscoped" ]]; then
  ok "udev: every usb rule has TAG+=uaccess"
else
  fail "udev: usb rule without uaccess: $unscoped"
fi

# 5. One version everywhere we pin it by hand.
if [[ "$version" == "$tauri_version" ]]; then
  ok "version: tauri.conf.json == workspace ($version)"
else
  fail "version: tauri.conf.json $tauri_version != workspace $version"
fi
winget_version="$(python3 -c 'import yaml;print(yaml.safe_load(open("packaging/windows/dev.openmirror.OpenMirror.yaml"))["PackageVersion"])')"
if [[ "$version" == "$winget_version" ]]; then
  ok "version: winget manifest == workspace ($version)"
else
  fail "version: winget $winget_version != workspace $version"
fi
for script in packaging/linux/build-deb.sh packaging/linux/build-appimage.sh; do
  default_version="$(sed -n 's/^VERSION="${1:-\(.*\)}"$/\1/p' "$script")"
  if [[ "$version" == "$default_version" ]]; then
    ok "version: $script default == $version"
  else
    fail "version: $script default '$default_version' != $version"
  fi
done
pkgver="$(sed -n 's/^pkgver=\(.*\)$/\1/p' packaging/linux/arch/PKGBUILD)"
if [[ "$version" == "$pkgver" ]]; then
  ok "version: PKGBUILD pkgver == $version"
else
  fail "version: PKGBUILD pkgver '$pkgver' != $version"
fi

# 6. winget manifest: real 64-hex SHA or an explicit PENDING placeholder.
if python3 - "$version" <<'PY'
import re
import sys
import yaml

text = open("packaging/windows/dev.openmirror.OpenMirror.yaml").read()
data = yaml.safe_load(text)
assert data["PackageVersion"] == sys.argv[1], "PackageVersion drift"
installer = data["Installers"][0]
sha = installer["InstallerSha256"]
assert isinstance(sha, str), f"InstallerSha256 must be a quoted string, got {type(sha).__name__}"
assert re.fullmatch(r"[0-9a-f]{64}", sha), f"bad InstallerSha256: {sha}"
if set(sha) == {"0"}:
    assert "PENDING" in text, "placeholder SHA needs an explicit PENDING marker"
assert f"/v{sys.argv[1]}/" in installer["InstallerUrl"], "InstallerUrl version drift"
PY
then
  ok "winget manifest"
else
  fail "winget manifest"
fi

# 7. Desktop entry, icon name and udev rule are installed under the app id.
desktop=packaging/linux/openmirror.desktop
icon="$(sed -n 's/^Icon=//p' "$desktop")"
if [[ "$icon" == "$app_id" ]]; then
  ok "desktop entry: Icon=$icon"
else
  fail "desktop entry: Icon=$icon must equal $app_id"
fi
grep -qF "APP_ID=\"${app_id}\"" packaging/linux/build-deb.sh \
  && ok "deb APP_ID=$app_id" \
  || fail "deb APP_ID must be $app_id"
grep -qF '${APP_ID}.desktop' packaging/linux/build-deb.sh \
  && ok "deb installs \${APP_ID}.desktop" \
  || fail "deb does not install \${APP_ID}.desktop"
grep -qF '${APP_ID}.png' packaging/linux/build-deb.sh \
  && ok "deb installs \${APP_ID}.png" \
  || fail "deb does not install \${APP_ID}.png"
grep -qF "${icon}.svg" packaging/linux/arch/PKGBUILD \
  && ok "PKGBUILD installs ${icon}.svg" \
  || fail "PKGBUILD does not install ${icon}.svg"
grep -qF "${icon}.svg" packaging/linux/flatpak/dev.openmirror.desktop.yml \
  && ok "flatpak installs ${icon}.svg" \
  || fail "flatpak does not install ${icon}.svg"
for packager in packaging/linux/build-deb.sh packaging/linux/arch/PKGBUILD; do
  grep -q '51-openmirror-android.rules' "$packager" \
    && ok "$packager bundles the udev rule" \
    || fail "$packager does not bundle the udev rule"
done

# 8. Checksum script: generate, verify, and detect tampering.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/artifacts"
printf 'msi fixture' > "$tmp/artifacts/OpenMirror_0.0.0_x64_en-US.msi"
printf 'deb fixture' > "$tmp/artifacts/openmirror_0.0.0_amd64.deb"
if scripts/generate-checksums.sh "$tmp/artifacts" >/dev/null && sha_verify "$tmp/artifacts" >/dev/null; then
  ok "checksums: generate + verify"
else
  fail "checksums: generate + verify"
fi
printf 'tampered' >> "$tmp/artifacts/openmirror_0.0.0_amd64.deb"
if sha_verify "$tmp/artifacts" >/dev/null 2>&1; then
  fail "checksums: tamper not detected"
else
  ok "checksums: tamper detected"
fi

# 9. winget SHA injection: placeholder replaced with the artifact's real digest.
cp packaging/windows/dev.openmirror.OpenMirror.yaml "$tmp/winget.yaml"
head -c 2048 /dev/urandom > "$tmp/OpenMirror_9.9.9_x64_en-US.msi"
if scripts/update-winget-manifest.sh 9.9.9 "$tmp/OpenMirror_9.9.9_x64_en-US.msi" "$tmp/winget.yaml" >/dev/null; then
  expected_sha="$(sha_file "$tmp/OpenMirror_9.9.9_x64_en-US.msi")"
  actual_sha="$(python3 -c 'import sys,yaml;print(yaml.safe_load(open(sys.argv[1]))["Installers"][0]["InstallerSha256"])' "$tmp/winget.yaml")"
  actual_version="$(python3 -c 'import sys,yaml;print(yaml.safe_load(open(sys.argv[1]))["PackageVersion"])' "$tmp/winget.yaml")"
  if [[ "$actual_sha" == "$expected_sha" && "$actual_version" == 9.9.9 ]]; then
    ok "winget injection: version + SHA replaced"
  else
    fail "winget injection: got $actual_version/$actual_sha, want 9.9.9/$expected_sha"
  fi
  grep -q 'PENDING' "$tmp/winget.yaml" \
    && fail "winget injection: PENDING marker left behind" \
    || ok "winget injection: PENDING marker cleared"
else
  fail "winget injection: script failed"
fi

# 10. PKGBUILD builds from makepkg's $srcdir, not the checkout.
pkgbuild=packaging/linux/arch/PKGBUILD
grep -q '^pkgver()' "$pkgbuild" \
  && ok "PKGBUILD: pkgver() present for VCS source" \
  || fail "PKGBUILD: missing pkgver()"
grep -q '^source=("git+' "$pkgbuild" \
  && ok "PKGBUILD: git source" \
  || fail "PKGBUILD: missing git source"
grep -q 'startdir' "$pkgbuild" \
  && fail "PKGBUILD: builds outside \$srcdir (startdir)" \
  || ok "PKGBUILD: builds in \$srcdir"

# 11. Release gate parser self-test (fail-closed, exact row set).
if scripts/release-gate.sh --self-test >/dev/null; then
  ok "release-gate: self-test"
else
  fail "release-gate: self-test"
fi

# 12. Publish release must fail before any gh invocation when the gate fails.
publish_tmp="$tmp/publish-gate"
mkdir -p "$publish_tmp/scripts" "$publish_tmp/docs" "$publish_tmp/bin"
cp scripts/publish-release.sh scripts/release-gate.sh "$publish_tmp/scripts/"
cat > "$publish_tmp/bin/gh" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$GH_LOG"
if [[ "$*" == "release view"* ]]; then
  echo true
fi
SH
chmod +x "$publish_tmp/bin/gh"
write_gate() {
  {
    printf '# test\n\n## Gate\n\n| ID | Item | Status | Evidence |\n|---|---|---|---|\n'
    for i in $(seq 1 11); do
      status=GREEN
      if [[ "$1" == "pending" && "$i" == 6 ]]; then status=PENDING; fi
      printf '| G%s | item %s | %s | evidence |\n' "$i" "$i" "$status"
    done
  } > "$publish_tmp/docs/RELEASE_GATE.md"
}
gh_log="$publish_tmp/gh.log"
write_gate pending
if GH_LOG="$gh_log" PATH="$publish_tmp/bin:$PATH" \
  bash "$publish_tmp/scripts/publish-release.sh" v0.2.0-rc.3 >/dev/null 2>&1; then
  fail "publish-release: failing gate allowed publish"
elif [[ -e "$gh_log" ]]; then
  fail "publish-release: invoked gh despite failing gate"
else
  ok "publish-release: failing gate exits before gh"
fi
write_gate green
if GH_LOG="$gh_log" PATH="$publish_tmp/bin:$PATH" \
  bash "$publish_tmp/scripts/publish-release.sh" v0.2.0-rc.3 >/dev/null 2>&1 \
  && grep -qx 'release edit v0.2.0-rc.3 --draft=false' "$gh_log"; then
  ok "publish-release: green gate reaches draft edit"
else
  fail "publish-release: green gate did not publish via gh"
fi

if ((failures > 0)); then
  printf '\n%d packaging check(s) failed\n' "$failures" >&2
  exit 1
fi
printf '\nAll packaging checks passed.\n'
