#!/usr/bin/env python3
"""Release zune-image: its crates to crates.io, the wasm build to npm, the Python bindings to
PyPI, then a git tag, which makes GitHub build the command line's binaries.

    scripts/release.py              show what would be released, and change nothing
    scripts/release.py --check      also change the versions and run `cargo publish --dry-run`
                                    on every crate, then put the files back
    scripts/release.py --publish    change the versions, check, commit, publish every crate in
                                    dependency order, tag the release and push

A crate is released when crates.io doesn't have its current version yet, or when the files
that would go into its .crate differ from the .crate crates.io has for that version. Released
crates that were already on crates.io get their version bumped (--bump, patch by default).
Crates that depend on a released crate have their version requirement raised to the new
version, and if a bump isn't semver compatible (0.5.x to 0.6.0), they are released too.

The wasm build (crates/zune-wasm, `zune-image` on npm) and the Python bindings
(crates/zune-python, `zune-image` on PyPI) bundle the crates they're built from, so they are
released when their own files change or when any crate inside them is released. npm gets
them through crates/zune-wasm/scripts/publish-npm.sh. PyPI gets them from GitHub Actions:
the tag this script pushes makes .github/workflows/zune_python.yml build wheels for Linux,
Windows and macOS and upload them, so here the Python package only gets its version
bumped. --pypi-local uploads from this computer instead: maturin builds the source and the
wheels for this computer only, and uv uploads them.

The release itself is the root `zune` package: its version becomes the git tag, which
starts .github/workflows/release.yml (cargo-dist) on GitHub.

A version that isn't on its registry yet is published as it is, without a bump, and a
`zune` version without a tag is used as it is. So if publishing stops halfway (a network
error, a failed upload), fix the cause, commit if needed, and run --publish again: it
carries on with what's missing. Nothing is bumped twice.

Options:
    --bump patch|minor|major   how to bump versions (default: patch)
    --all                      release every crate, changed or not
    --skip a,b                 leave these out (crate names; zune-wasm and zune-python for
                               npm and PyPI), as well as the crates in SKIP below
    --remote NAME              where to push (default: origin)
    --no-push                  commit, publish and tag, but don't push
    --git-only                 publish nothing: tag the release and push (bumping zune's
                               version first if its tag is on the remote already)
    --pypi-local               upload the Python package from this computer, not GitHub
    --yes                      don't ask before publishing
    --no-verify                skip the dry run (not recommended)

Needs: git, cargo 1.90 or newer (for `cargo publish --dry-run` of several crates at once),
a crates.io token (`cargo login`) and Python 3.8 or newer. For npm: what publish-npm.sh needs
(wasm-pack, the wasm32 target, Node, `npm login`). For PyPI with --pypi-local: maturin, which
builds, uv, which uploads, and a PyPI API token in PYPI_TOKEN (or UV_PUBLISH_TOKEN).
"""

import argparse
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.request

# Crates that are never published to crates.io: they ship some other way
SKIP = {
    "zune",             # the root package: its version is the release and the git tag
    "zune-bin",         # the command line, released as binaries by cargo-dist
    "zune-capi",        # the C library
    "zune-wasm",        # npm, with crates/zune-wasm/scripts/publish-npm.sh
    "zune-python",      # PyPI, with maturin
}
RELEASE_PACKAGE = "zune"
# the command line's crate: `zune --version` prints its version, so it follows the release
BIN_PACKAGE = "zune-bin"
COMMIT_PREFIX = "Release "

# Packages released somewhere other than crates.io, built from the crates in the workspace
EXTRAS = {
    "zune-wasm": {"registry": "npm", "package": "zune-image", "dir": "crates/zune-wasm"},
    "zune-python": {"registry": "PyPI", "package": "zune-image", "dir": "crates/zune-python"},
}
# changes here don't change what is published
EXTRA_IGNORE = ("tests/", "examples/", "scripts/", ".github/", ".env/", "fuzz/", ".gitignore")


# ---------------------------------------------------------------------------------- output

def bold(s):
    return f"\033[1m{s}\033[0m" if sys.stdout.isatty() else s


def step(s):
    print(f"\n{bold('==> ' + s)}", flush=True)


def die(s):
    print(f"\033[31merror:\033[0m {s}" if sys.stderr.isatty() else f"error: {s}", file=sys.stderr)
    sys.exit(1)


def run(*cmd, capture=True, check=True, env=None, terminal=False):
    """Run a command; return its stdout. terminal=True reads the keyboard even when this
    script's own input isn't a terminal, for npm and maturin's sign-in prompts."""
    if not capture:
        print(bold("$ ") + " ".join(cmd), flush=True)
    stdin = None
    if terminal and not sys.stdin.isatty():
        try:
            stdin = open("/dev/tty")
        except OSError:
            pass
    r = subprocess.run(cmd, stdout=subprocess.PIPE if capture else None, text=True, env=env, stdin=stdin)
    if check and r.returncode != 0:
        die(f"`{' '.join(cmd)}` failed")
    return r.stdout if capture else r.returncode


# ---------------------------------------------------------------------------------- versions

def parse_version(v):
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+.*)?", v)
    if not m:
        die(f"can't read the version {v!r}")
    return int(m[1]), int(m[2]), int(m[3]), m[4]


def version_key(v):
    """Something to sort by: a prerelease comes before its release"""
    major, minor, patch, pre = parse_version(v)
    pre_key = (1,) if pre is None else (0,) + tuple(
        (0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split("."))
    return (major, minor, patch, pre_key)


def bump(v, kind):
    major, minor, patch, pre = parse_version(v)
    if kind == "patch":
        return f"{major}.{minor}.{patch}" if pre else f"{major}.{minor}.{patch + 1}"
    if kind == "minor":
        return f"{major}.{minor}.0" if pre and patch == 0 else f"{major}.{minor + 1}.0"
    if pre and minor == 0 and patch == 0:
        return f"{major}.0.0"
    return f"{major + 1}.0.0"


def matches(req, v):
    """Whether version v meets the requirement req, for the forms Cargo.toml files use"""
    for part in req.split(","):
        part = part.strip()
        if not part or part == "*":
            continue
        m = re.fullmatch(r"(\^|=|~|>=|<=|>|<)?\s*(\d+)(?:\.(\d+))?(?:\.(\d+))?(-[0-9A-Za-z.-]+)?", part)
        if not m:
            die(f"can't read the version requirement {req!r}")
        op = m[1] or "^"
        major, minor, patch = int(m[2]), m[3], m[4]
        floor = f"{major}.{minor or 0}.{patch or 0}{m[5] or ''}"
        k, f = version_key(v), version_key(floor)
        if op == "=":
            if minor is None or patch is None:
                ok = parse_version(v)[:3][: 1 + (minor is not None) + (patch is not None)] == \
                    (major, int(minor or 0), int(patch or 0))[: 1 + (minor is not None) + (patch is not None)]
            else:
                ok = k == f
        elif op == ">=":
            ok = k >= f
        elif op == ">":
            ok = k > f
        elif op == "<=":
            ok = k <= f
        elif op == "<":
            ok = k < f
        elif op == "~":
            vm = parse_version(v)
            ok = k >= f and vm[0] == major and (minor is None or vm[1] == int(minor))
        else:  # caret
            vm = parse_version(v)
            if k < f:
                ok = False
            elif major > 0 or minor is None:
                ok = vm[0] == major
            elif int(minor) > 0 or patch is None:
                ok = vm[0] == 0 and vm[1] == int(minor)
            else:
                ok = vm[:3] == (0, 0, int(patch))
        if not ok:
            return False
    return True


def compatible(old, new):
    """Whether a crate asking for ^old accepts new"""
    return matches(f"^{old}", new)


# ---------------------------------------------------------------------------------- crates.io

def fetch(url, timeout=30):
    """GET a URL, trying again on network errors (a dropped connection or a DNS hiccup).
    HTTP errors, such as 404, are raised at once."""
    import time
    req = urllib.request.Request(url, headers={"User-Agent": "zune-image release script",
                                               "Accept": "application/json"})
    for attempt in range(5):
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return r.read()
        except urllib.error.HTTPError:
            raise
        except (urllib.error.URLError, OSError) as e:
            if attempt == 4:
                reason = getattr(e, "reason", e)
                die(f"can't reach {url.split('/')[2]} ({reason}). Is this computer online? "
                    "Nothing was published by this step; run the same command again.")
            wait = 2 ** attempt
            print(f"  {url.split('/')[2]} didn't answer ({getattr(e, 'reason', e)}), trying again in {wait} s",
                  flush=True)
            time.sleep(wait)

_index_cache = {}


def published_versions(name):
    """The versions of a crate on crates.io, from the sparse index"""
    if name in _index_cache:
        return _index_cache[name]
    n = name.lower()
    prefix = {1: "1", 2: "2", 3: f"3/{n[0]}"}.get(len(n), f"{n[:2]}/{n[2:4]}")
    url = f"https://index.crates.io/{prefix}/{n}"
    try:
        lines = fetch(url).decode().splitlines()
        versions = {json.loads(line)["vers"] for line in lines if line.strip()}
    except urllib.error.HTTPError as e:
        if e.code != 404:
            die(f"crates.io's index answered {e.code} for {name}")
        versions = set()
    _index_cache[name] = versions
    return versions


def _get_json(url):
    try:
        return json.loads(fetch(url).decode())
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        die(f"{url} answered {e.code}")


def registry_versions(registry, package):
    key = (registry, package)
    if key not in _index_cache:
        if registry == "npm":
            data = _get_json(f"https://registry.npmjs.org/{package}") or {}
            _index_cache[key] = set(data.get("versions", {}))
        else:
            data = _get_json(f"https://pypi.org/pypi/{package}/json") or {}
            _index_cache[key] = set(data.get("releases", {}))
    return _index_cache[key]


# ---------------------------------------------------------------------------------- the workspace

class Crate:
    def __init__(self, pkg, root):
        self.name = pkg["name"]
        self.version = pkg["version"]
        self.manifest = pkg["manifest_path"]
        self.dir = os.path.relpath(os.path.dirname(self.manifest), root)
        self.publish = pkg.get("publish")  # None: anywhere; []: nowhere
        self.deps = pkg["dependencies"]
        self.new_version = None   # set when it is bumped
        self.reason = None        # why it is released, or None

    @property
    def final(self):
        return self.new_version or self.version


def workspace(root):
    meta = json.loads(run("cargo", "metadata", "--format-version", "1", "--no-deps"))
    members = set(meta["workspace_members"])
    crates = {}
    for pkg in meta["packages"]:
        if pkg["id"] in members:
            crates[pkg["name"]] = Crate(pkg, root)
    return crates


def local_deps(crate, crates, kinds=(None, "build")):
    """The workspace crates this one depends on"""
    return [d for d in crate.deps if d["name"] in crates and d.get("path") and d["kind"] in kinds]


def publishable(crates, skip):
    """The crates to consider, in dependency order"""
    names = [n for n, c in crates.items()
             if n not in skip and c.publish != [] and c.dir.startswith("crates" + os.sep)]
    order, seen = [], set()

    def visit(n, path=()):
        if n in seen:
            return
        if n in path:
            die("the crates depend on each other in a cycle: " + " -> ".join(path + (n,)))
        for d in local_deps(crates[n], crates):
            if d["name"] in names:
                visit(d["name"], path + (n,))
        seen.add(n)
        order.append(n)

    for n in sorted(names):
        visit(n)
    return order


_package_lists = {}


def packaged_files(crate):
    """The files that go into the crate's .crate, relative to its directory"""
    if crate.name not in _package_lists:
        out = run("cargo", "package", "--list", "--allow-dirty", "-p", crate.name)
        generated = {"Cargo.toml.orig", ".cargo_vcs_info.json", "Cargo.lock"}
        _package_lists[crate.name] = [f for f in out.splitlines() if f and f not in generated]
    return _package_lists[crate.name]


def version_commit(crate):
    """The last commit that changed the crate's version line"""
    rel = os.path.join(crate.dir, "Cargo.toml")
    pattern = r'^version *= *"' + re.escape(crate.version) + '"'
    out = run("git", "log", "-1", "--format=%H", "-G", pattern, "--", rel).strip()
    return out or None


def published_crate(name, version, root):
    """The files of a published .crate, by their path in the package"""
    import io
    import tarfile
    cache = os.path.join(root, "target", "release-script", f"{name}-{version}.crate")
    if not os.path.exists(cache):
        url = f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
        try:
            data = fetch(url, timeout=60)
        except urllib.error.HTTPError as e:
            die(f"can't download {url}: {e}")
        os.makedirs(os.path.dirname(cache), exist_ok=True)
        with open(cache, "wb") as f:
            f.write(data)
    files = {}
    with tarfile.open(cache, "r:gz") as tar:
        prefix = f"{name}-{version}/"
        for m in tar.getmembers():
            if m.isfile() and m.name.startswith(prefix):
                files[m.name[len(prefix):]] = tar.extractfile(m).read()
    return files


def changed_files(crate, root):
    """Files of the crate that differ from the same version on crates.io"""
    published = published_crate(crate.name, crate.version, root)
    # crates.io has Cargo.toml as cargo rewrote it; the one we wrote is Cargo.toml.orig
    published["Cargo.toml"] = published.pop("Cargo.toml.orig", published.get("Cargo.toml", b""))
    ignore = {".cargo_vcs_info.json", "Cargo.lock"}
    local = set(packaged_files(crate)) | {"Cargo.toml"}
    changed = []
    for f in sorted(local | set(published)):
        if f in ignore:
            continue
        path = os.path.join(root, crate.dir, f)
        if f not in published:
            changed.append(f + " (new)")
        elif f not in local:
            changed.append(f + " (removed)")
        elif os.path.exists(path):
            with open(path, "rb") as fh:
                if fh.read() != published[f]:
                    changed.append(f)
        # else: a file from outside the crate's folder, such as readme = "../../README.md"
    return changed


# ---------------------------------------------------------------------------------- the plan

def plan(crates, order, kind, everything, root):
    """Decide what is released and at which version"""
    for name in order:
        c = crates[name]
        on_crates_io = published_versions(name)
        if c.version not in on_crates_io:
            c.reason = "new crate" if not on_crates_io else "this version isn't on crates.io"
            # a minor or major release moves a version still in the published series too
            newest = max(on_crates_io, key=version_key) if on_crates_io else None
            if newest and kind != "patch" and compatible(newest, c.version):
                c.new_version = bump(newest, kind)
            continue
        if everything:
            c.reason = "--all"
        else:
            changed = changed_files(c, root)
            if changed:
                shown = ", ".join(changed[:3]) + (f" and {len(changed) - 3} more" if len(changed) > 3 else "")
                c.reason = f"differs from crates.io: {shown}"
        if c.reason:
            c.new_version = bump(c.version, kind)

    # a dependent whose requirement the new version doesn't meet has to be released too
    changed = True
    while changed:
        changed = False
        for name in order:
            c = crates[name]
            for d in local_deps(c, crates):
                dep = crates[d["name"]]
                if dep.new_version and d["req"] != "*" and not matches(d["req"], dep.new_version) and not c.reason:
                    c.reason = f"needs {dep.name} {dep.new_version}"
                    if c.version in published_versions(name):
                        c.new_version = bump(c.version, kind)
                    changed = True
    return [n for n in order if crates[n].reason]


# ---------------------------------------------------------------------------------- editing Cargo.toml

def set_package_version(path, new):
    text = open(path).read()
    m = re.search(r"(?ms)^\[package\]\s*$(.*?)(?=^\[)", text + "\n[")
    if not m:
        die(f"no [package] in {path}")
    section = m.group(1)
    section2, n = re.subn(r'(?m)^(version\s*=\s*")[^"]*(")', lambda x: x[1] + new + x[2], section, count=1)
    if n != 1:
        die(f"no version in [package] of {path}")
    text = text[:m.start(1)] + section2 + text[m.end(1):]
    open(path, "w").write(text)


def set_dependency_version(path, dep, new):
    """Raise the version requirement on `dep` everywhere in a Cargo.toml, keeping its operator"""
    text = open(path).read()

    def fix_req(m):
        op = re.match(r"[\^=~]?", m[2])[0]
        return m[1] + op + new + m[3]

    name = re.escape(dep)
    # zune-core = { path = "..", version = "^0.5.1", ... }
    def inline(m):
        return re.sub(r'(\bversion\s*=\s*")([^"]*)(")', fix_req, m[0], count=1)
    text = re.sub(r'(?m)^\s*' + name + r'\s*=\s*\{[^}\n]*\}', inline, text)
    # [dependencies.zune-core] ... version = "^0.5.1"
    def table(m):
        return re.sub(r'(?m)^(\s*version\s*=\s*")([^"]*)(")', fix_req, m[0], count=1)
    text = re.sub(r'(?ms)^\[[^\]\n]*dependencies\.' + name + r'\]\s*$.*?(?=^\[|\Z)', table, text)
    open(path, "w").write(text)


def apply(crates, release, root):
    """Write the new versions and requirements. Returns the files changed."""
    touched = set()
    for name in release:
        c = crates[name]
        if c.new_version:
            set_package_version(c.manifest, c.new_version)
            touched.add(c.manifest)
    for c in crates.values():
        for d in c.deps:
            dep = crates.get(d["name"])
            if not dep or not d.get("path") or d["req"] == "*":
                continue
            # released crates ask for what they were built with; everyone else only
            # where their requirement no longer matches
            raise_floor = c.name in release and dep.reason and d["kind"] in (None, "build")
            if raise_floor or not matches(d["req"], dep.final):
                if d["req"].lstrip("^=~ ") != dep.final:
                    set_dependency_version(c.manifest, dep.name, dep.final)
                    touched.add(c.manifest)
    return sorted(touched)


# ---------------------------------------------------------------------------------- npm and PyPI

class Extra:
    """A package for npm or PyPI, built from crates in the workspace"""

    def __init__(self, name, config, root):
        self.name = name
        self.registry = config["registry"]
        self.package = config["package"]
        self.dir = config["dir"]
        self.manifest = os.path.join(root, self.dir, "Cargo.toml")
        text = open(self.manifest).read()
        m = re.search(r'(?ms)^\[package\].*?^version\s*=\s*"([^"]+)"', text)
        if not m:
            die(f"no version in {self.manifest}")
        self.version = m[1]
        self.direct = set(re.findall(r'(?m)^\s*(zune-[\w-]+)\s*=\s*\{[^}\n]*\bpath\s*=', text)) | \
            set(re.findall(r'(?m)^\[dependencies\.(zune-[\w-]+)\]', text))
        self.new_version = None
        self.reason = None

    @property
    def final(self):
        return self.new_version or self.version

    def bundled(self, crates):
        """Every workspace crate that ends up inside the package"""
        todo, seen = [d for d in self.direct if d in crates], set()
        while todo:
            n = todo.pop()
            if n not in seen:
                seen.add(n)
                todo += [d["name"] for d in local_deps(crates[n], crates)]
        return seen


def extras_of(root, skip):
    out = {}
    for name, config in EXTRAS.items():
        if name not in skip and os.path.exists(os.path.join(root, config["dir"], "Cargo.toml")):
            out[name] = Extra(name, config, root)
    return out


def plan_extras(extras, crates, kind, everything):
    for x in extras.values():
        on = registry_versions(x.registry, x.package)
        if x.version not in on:
            x.reason = f"new on {x.registry}" if not on else f"this version isn't on {x.registry}"
            continue
        if everything:
            x.reason = "--all"
        else:
            base = version_commit(x)
            if not base:
                x.reason = "no commit sets this version"
            else:
                out = run("git", "diff", "--name-only", base, "HEAD", "--", x.dir)
                files = [os.path.relpath(f, x.dir) for f in out.splitlines()]
                files = [f for f in files if not f.startswith(EXTRA_IGNORE)]
                if files:
                    shown = ", ".join(files[:3]) + (f" and {len(files) - 3} more" if len(files) > 3 else "")
                    x.reason = f"changed: {shown}"
            if not x.reason:
                inside = sorted(n for n in x.bundled(crates) if crates[n].reason)
                if inside:
                    x.reason = "bundles " + ", ".join(f"{n} {crates[n].final}" for n in inside[:3]) + \
                        (f" and {len(inside) - 3} more" if len(inside) > 3 else "")
        if x.reason:
            x.new_version = bump(x.version, kind)


def macos_universal():
    """maturin's arguments for one wheel for both kinds of Mac, when rustup has both targets"""
    if sys.platform != "darwin":
        return []
    installed = run("rustup", "target", "list", "--installed", check=False) or ""
    if {"aarch64-apple-darwin", "x86_64-apple-darwin"} <= set(installed.split()):
        return ["--target", "universal2-apple-darwin"]
    return []


def check_extra(x, root):
    """Build the package without publishing it"""
    if x.registry == "npm":
        return run("bash", os.path.join(root, x.dir, "scripts", "publish-npm.sh"), capture=False, check=False) == 0
    out = os.path.join(root, "target", "release-check-wheels")
    return run("maturin", "build", "--release", "--sdist", "-m", x.manifest, "--out", out,
               *macos_universal(), capture=False, check=False, env=shared_target(root)) == 0


def publish_extra(x, root):
    if x.registry == "npm":
        # --allow-dirty: this script has checked already that nothing tracked is uncommitted;
        # what's left is untracked files (tests, examples) that don't go into the package
        return run("bash", os.path.join(root, x.dir, "scripts", "publish-npm.sh"), "--publish",
                   "--tag", "latest", "--allow-dirty", capture=False, check=False, terminal=True) == 0
    # maturin builds and uv uploads (maturin's own upload is deprecated, and PyPI takes only
    # API tokens now)
    import glob
    import shutil
    out = os.path.join(root, "target", "pypi-dist")
    shutil.rmtree(out, ignore_errors=True)
    if run("maturin", "build", "--release", "--sdist", "-m", x.manifest, "--out", out,
           *macos_universal(), capture=False, check=False, env=shared_target(root)) != 0:
        return False
    files = sorted(glob.glob(os.path.join(out, "*")))
    env = dict(os.environ)
    if os.environ.get("PYPI_TOKEN"):
        env["UV_PUBLISH_TOKEN"] = os.environ["PYPI_TOKEN"]
    # --check-url: files PyPI has already are skipped, so a second run carries on
    return run("uv", "publish", "--check-url", "https://pypi.org/simple/", *files,
               capture=False, check=False, env=env, terminal=True) == 0


def shared_target(root):
    """zune-python is outside the workspace; let it reuse the workspace's build"""
    return dict(os.environ, CARGO_TARGET_DIR=os.path.join(root, "target"))


def pypi_credentials():
    """Whether uv will have a PyPI token"""
    return any(os.environ.get(v) for v in ("PYPI_TOKEN", "UV_PUBLISH_TOKEN"))


def tools_for(extras, publishing, pypi_local=False):
    """Stop early if a tool the release needs is missing"""
    from shutil import which
    for x in extras.values():
        if not x.reason:
            continue
        if x.registry == "PyPI" and publishing and not pypi_local:
            continue  # GitHub Actions builds and uploads it
        needs = ["node", "npm", "wasm-pack"] if x.registry == "npm" else ["maturin"]
        missing = [t for t in needs if not which(t)]
        if x.registry == "PyPI" and publishing and not which("uv"):
            missing.append("uv")
        if missing:
            hint = "pip install maturin; uv: https://docs.astral.sh/uv/" if x.registry == "PyPI" else "see publish-npm.sh --help"
            die(f"{x.name} needs {', '.join(missing)} ({hint}), or leave it out with --skip {x.name}")
        if x.registry == "PyPI" and publishing and not pypi_credentials():
            die("PyPI needs an API token. Make one at https://pypi.org/manage/account/token/ "
                "(for the first upload its scope has to be the whole account, since the project "
                "doesn't exist yet), then: export PYPI_TOKEN=pypi-... and run this again. Or "
                f"leave PyPI out with --skip {x.name}.")
        if publishing and x.registry == "npm" and run("npm", "whoami", check=False).strip() == "":
            die(f"not logged in to npm: run npm login, or leave it out with --skip {x.name}")


def without_lock(root, cmd):
    """Run a cargo publish without the workspace's Cargo.lock, then put the lock back.

    The lock pins the crates.io copies of our own crates that other crates pull in (the tiff
    crate, a dev-dependency of zune-tiff, depends on zune-jpeg from crates.io). cargo
    publish resolves the package against that lock, and an old pin conflicts with the
    version being released. Without the lock it resolves the way users of the crate will.
    """
    lock = os.path.join(root, "Cargo.lock")
    aside = lock + ".release-backup"
    if os.path.exists(aside):
        os.replace(aside, lock)  # left behind by a run that was killed
    if os.path.exists(lock):
        os.replace(lock, aside)
    try:
        return run(*cmd, capture=False, check=False) == 0
    finally:
        if os.path.exists(aside):
            os.replace(aside, lock)


# ---------------------------------------------------------------------------------- git

def git_clean():
    """No uncommitted changes, apart from Cargo.lock, which cargo rewrites by itself"""
    out = run("git", "status", "--porcelain", "--untracked-files=no").splitlines()
    return all(line[3:] == "Cargo.lock" for line in out)


def tag_released(tag, remote):
    """Whether the tag is on the remote, which is what makes it a release"""
    r = subprocess.run(["git", "ls-remote", "--exit-code", "--tags", remote, f"refs/tags/{tag}"],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if r.returncode not in (0, 2):
        die(f"can't reach the remote {remote}: {r.stderr.strip()}")
    return r.returncode == 0


def restore(files):
    if files:
        run("git", "checkout", "--", *files)


def untracked_in_packages(crates, names, root):
    """Files a .crate would contain that git doesn't track: cargo refuses to publish those"""
    tracked = set(run("git", "ls-files").splitlines())
    problems = []
    for n in names:
        c = crates[n]
        for f in packaged_files(c):
            rel = os.path.normpath(os.path.join(c.dir, f))
            if rel not in tracked and os.path.exists(os.path.join(root, rel)):
                problems.append(rel)
    return problems


def tag_and_push(tag, args):
    step(f"Tagging {tag}")
    if run("git", "tag", "--list", tag).strip():
        tagged = run("git", "rev-list", "-n", "1", tag).strip()
        if tagged != run("git", "rev-parse", "HEAD").strip():
            die(f"there's a tag {tag} already, on another commit. If it was never pushed, delete "
                f"it (git tag -d {tag}) and run this again.")
        print("  tagged already")
    else:
        run("git", "tag", "-a", tag, "-m", f"Release {tag}")
    if args.no_push:
        print(f"Not pushed. When ready: git push {args.remote} HEAD && git push {args.remote} {tag}")
        return
    step(f"Pushing to {args.remote}")
    branch = run("git", "rev-parse", "--abbrev-ref", "HEAD").strip()
    if branch == "HEAD":
        die(f"not on a branch, so not pushed. Push the commit and then the tag {tag} yourself.")
    run("git", "push", args.remote, branch, capture=False)
    run("git", "push", args.remote, tag, capture=False)
    print(f"\nDone. On GitHub, release.yml is building the binaries for {tag}, and "
          "zune_python.yml the Python wheels, which it uploads to PyPI if their version is new.")


def sync_bin_version(crates, tag):
    """Give zune-bin the release's version; returns the file changed, if any"""
    bin_pkg = crates.get(BIN_PACKAGE)
    if bin_pkg and bin_pkg.version != tag:
        set_package_version(bin_pkg.manifest, tag)
        return [bin_pkg.manifest]
    return []


def git_only(root_pkg, args, root, crates):
    """--git-only: no registries, just the tag and the push"""
    if not git_clean():
        die("there are uncommitted changes. Commit or stash them first.")
    tag_done = tag_released(root_pkg.version, args.remote)
    tag = bump(root_pkg.version, args.bump) if tag_done else root_pkg.version
    step(f"Release {tag}, git only")
    if tag_done:
        print(f"  {root_pkg.version} is tagged on {args.remote} already: {RELEASE_PACKAGE} "
              f"{root_pkg.version} -> {tag}, committed")
    bin_pkg = crates.get(BIN_PACKAGE)
    if bin_pkg and bin_pkg.version != tag:
        print(f"  {BIN_PACKAGE} {bin_pkg.version} -> {tag} (what zune --version prints), committed")
    where = "" if args.no_push else f", then push the branch and the tag to {args.remote}"
    print(f"  tag {tag} on {run('git', 'rev-parse', '--short', 'HEAD').strip()}{where}")
    if not args.yes:
        try:
            answer = input(f"Type {tag} to go ahead: ").strip()
        except EOFError:
            answer = ""
        if answer != tag:
            die("stopped; nothing was changed")
    touched = sync_bin_version(crates, tag)
    if tag_done:
        set_package_version(root_pkg.manifest, tag)
        touched.append(root_pkg.manifest)
    if touched:
        run("cargo", "update", "--workspace", "--quiet", capture=False)
        if os.path.exists("Cargo.lock") and run("git", "status", "--porcelain", "--", "Cargo.lock").strip():
            touched.append(os.path.join(root, "Cargo.lock"))
        run("git", "add", *touched)
        run("git", "commit", "--quiet", "-m", f"{COMMIT_PREFIX}{tag}")
    tag_and_push(tag, args)


# ---------------------------------------------------------------------------------- main

def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--publish", action="store_true")
    ap.add_argument("--bump", choices=["patch", "minor", "major"], default="patch")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--skip", default="")
    ap.add_argument("--remote", default="origin")
    ap.add_argument("--no-push", action="store_true")
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--no-verify", action="store_true")
    ap.add_argument("--git-only", action="store_true")
    ap.add_argument("--pypi-local", action="store_true")
    args = ap.parse_args()
    if args.check and args.publish:
        die("--check or --publish, not both")

    root = run("git", "rev-parse", "--show-toplevel").strip()
    os.chdir(root)
    skip = {s.strip() for s in args.skip.split(",") if s.strip()}

    lock_was_clean = run("git", "status", "--porcelain", "--", "Cargo.lock").strip() == ""
    if (args.check or args.publish) and not git_clean():
        die("there are uncommitted changes. Commit or stash them first: the release commit "
            "should hold only the version changes.")
    if args.check or (args.publish and not args.no_verify):
        cv = re.search(r"cargo (\d+)\.(\d+)", run("cargo", "--version"))
        if not cv or (int(cv[1]), int(cv[2])) < (1, 90):
            die("the dry run needs cargo 1.90 or newer (rustup update), or pass --no-verify")

    crates = workspace(root)
    if RELEASE_PACKAGE not in crates:
        die(f"no {RELEASE_PACKAGE} package in the workspace")
    if args.git_only:
        git_only(crates[RELEASE_PACKAGE], args, root, crates)
        return
    order = publishable(crates, SKIP | set(EXTRAS) | skip)
    extras = extras_of(root, skip)

    step("Looking at what changed")
    release = plan(crates, order, args.bump, args.all, root)
    plan_extras(extras, crates, args.bump, args.all)
    root_pkg = crates[RELEASE_PACKAGE]
    tag_done = tag_released(root_pkg.version, args.remote)
    tag = bump(root_pkg.version, args.bump) if tag_done else root_pkg.version
    extra_release = [x for x in extras.values() if x.reason]

    # ---- the plan
    step(f"Release {tag}")
    width = max([len(n) for n in order] + [len(n) for n in extras] + [5])
    print("  crates.io")
    for n in order:
        c = crates[n]
        if c.reason:
            change = f"{c.version} -> {c.new_version}" if c.new_version else c.version
            print(f"    {n:<{width}}  {change:<18}  {c.reason}")
    if not release:
        print("    nothing")
    unchanged = [n for n in order if not crates[n].reason]
    if unchanged:
        print(f"    unchanged: {', '.join(unchanged)}")
    for x in extras.values():
        by = " by GitHub Actions, after the tag is pushed" if x.registry == "PyPI" and not args.pypi_local else ""
        print(f"  {x.registry} ({x.package}, from {x.name}){by}")
        if x.reason:
            change = f"{x.version} -> {x.new_version}" if x.new_version else x.version
            print(f"    {change:<{width + 20}}  {x.reason}")
        else:
            print(f"    {x.version}, unchanged")
    print(f"  GitHub release: tag {tag}" + (f" ({RELEASE_PACKAGE} {root_pkg.version} -> {tag})" if tag_done else ""))
    left_out = sorted((SKIP - {RELEASE_PACKAGE}) - set(EXTRAS) | skip)
    print(f"  Not published: {', '.join(left_out)}")

    if not args.check and not args.publish:
        # cargo may have brought Cargo.lock up to date while looking; this run changes nothing
        if lock_was_clean and os.path.exists("Cargo.lock"):
            restore(["Cargo.lock"])
        print("\nNothing was changed. --check tries it, --publish does it.")
        return

    tools_for(extras, args.publish, args.pypi_local)
    problems = untracked_in_packages(crates, release, root)
    if problems:
        die("these files would go into a crate but git doesn't track them, so cargo won't "
            "publish. Commit them, delete them, or exclude them in the crate's Cargo.toml:\n  "
            + "\n  ".join(problems))

    # ---- versions
    step("Writing the new versions")
    touched = set(apply(crates, release, root))
    for x in extra_release:
        if x.new_version:
            set_package_version(x.manifest, x.new_version)
            touched.add(x.manifest)
    if tag_done:
        set_package_version(root_pkg.manifest, tag)
        touched.add(root_pkg.manifest)
    touched |= set(sync_bin_version(crates, tag))
    touched = sorted(touched)
    if touched:
        run("cargo", "update", "--workspace", "--quiet", capture=False)
    if os.path.exists("Cargo.lock") and run("git", "status", "--porcelain", "--", "Cargo.lock").strip():
        touched.append(os.path.join(root, "Cargo.lock"))
    if touched:
        for f in touched:
            print("  " + os.path.relpath(f, root))
        # read them back, to be sure the edits did what was planned
        after = workspace(root)
        for n in release:
            if after[n].version != crates[n].final:
                restore(touched)
                die(f"{n} should be {crates[n].final} but its Cargo.toml says {after[n].version}")
    else:
        print("  none: every version is new already")

    # ---- dry run: package and build every crate as crates.io would get it
    verified = False
    if release and (args.check or not args.no_verify):
        step("Dry run: packaging and building each crate the way crates.io will")
        cmd = ["cargo", "publish", "--dry-run", "--allow-dirty"]
        for n in release:
            cmd += ["-p", n]
        ok = without_lock(root, cmd)
        if not ok:
            restore(touched)
            die("the dry run failed; the versions were put back. Fix the crate above, commit, "
                "and try again.")
        verified = True

    if args.check:
        for x in extra_release:
            step(f"Building {x.registry}'s package without publishing it")
            if not check_extra(x, root):
                restore(touched)
                die(f"building {x.name} failed; the versions were put back")
        restore(touched)
        step("Everything built. The versions were put back; --publish does it for real.")
        return

    # ---- for real
    if not args.yes:
        what = [f"{len(release)} crates to crates.io"] if release else []
        what += [f"{x.package} {x.final} to {x.registry}" for x in extra_release
                 if x.registry != "PyPI" or args.pypi_local]
        where = "" if args.no_push else f", and push the commit and the tag to {args.remote}"
        print(f"\nThis will {'commit the versions, ' if touched else ''}publish "
              f"{', '.join(what) or 'nothing'}, tag {tag}{where}. A published version can't be "
              "taken back, only yanked or deprecated.")
        try:
            answer = input(f"Type {tag} to go ahead: ").strip()
        except EOFError:
            answer = ""
        if answer != tag:
            restore(touched)
            die("stopped; the versions were put back")

    if touched:
        step("Committing")
        body = "\n".join([f"{n} {crates[n].final}" for n in release] +
                         [f"{x.package} {x.final} on {x.registry}" for x in extra_release])
        run("git", "add", *touched)
        run("git", "commit", "--quiet", "-m", f"{COMMIT_PREFIX}{tag}", "-m", body or "Nothing published")

    if release:
        step("Publishing to crates.io")
    for n in release:
        _index_cache.pop(n, None)
        if crates[n].final in published_versions(n):
            print(f"  {n} {crates[n].final} is on crates.io already")
            continue
        cmd = ["cargo", "publish", "-p", n]
        if verified or args.no_verify:
            cmd.append("--no-verify")  # the dry run built each crate already
        if not without_lock(root, cmd):
            die(f"publishing {n} failed. Fix the cause and run --publish again: it carries on "
                "from here.")

    for x in extra_release:
        if x.registry == "PyPI" and not args.pypi_local:
            continue  # after the push, zune_python.yml builds every wheel and uploads them
        step(f"Publishing {x.package} {x.final} to {x.registry}")
        _index_cache.pop((x.registry, x.package), None)
        if x.final in registry_versions(x.registry, x.package):
            print(f"  it's there already")
            continue
        if not publish_extra(x, root):
            die(f"publishing to {x.registry} failed. Fix the cause and run --publish again: it "
                "carries on from here.")

    tag_and_push(tag, args)



if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
