import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Static contract checks for install.sh and the scripts/check_release.py release
// doctor. Nothing is executed, downloaded or installed.

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(TEST_DIR, '..');

function read(rel: string): string {
    return fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
}

function codeLines(script: string): string[] {
    return script
        .split('\n')
        .map((line) => line.trim())
        .filter((line) => line.length > 0 && !line.startsWith('#'));
}

describe('install.sh safety contract', () => {
    const script = read('install.sh');
    const lines = codeLines(script);

    it('is a strict POSIX sh script', () => {
        assert.ok(script.startsWith('#!/bin/sh\n'), 'shebang must be /bin/sh');
        assert.equal(lines[0], 'set -eu');
        assert.ok(!script.includes('\r'), 'install.sh must use LF line endings');
    });

    it('guards architecture and package manager before any network call', () => {
        const firstCurl = lines.findIndex((line) => line.includes('curl '));
        const archGuard = lines.findIndex((line) => line.includes('"$ARCH" != "x86_64"'));
        const dpkgGuard = lines.findIndex((line) => line.includes('command -v dpkg'));
        assert.ok(firstCurl > 0, 'expected curl calls');
        assert.ok(archGuard >= 0 && archGuard < firstCurl, 'arch guard must precede curl');
        assert.ok(dpkgGuard >= 0 && dpkgGuard < firstCurl, 'dpkg guard must precede curl');
    });

    it('only accepts semver-shaped release tags', () => {
        assert.ok(/case "\$VERSION" in\s+v\[0-9\]\*\.\[0-9\]\*\.\[0-9\]\*\)/.test(script));
        assert.ok(/Invalid or unexpected version tag/.test(script));
    });

    it('downloads over https with fail-fast curl into a trapped temp dir', () => {
        const trapLine = lines.findIndex((line) => line.startsWith('trap \'rm -rf "$TMP_DIR"\''));
        const mktemp = lines.findIndex((line) => line.includes('mktemp -d'));
        assert.ok(mktemp >= 0 && trapLine === mktemp + 1, 'trap must follow mktemp');
        assert.ok(/EXIT INT TERM/.test(lines[trapLine]));
        for (const line of lines.filter((l) => l.includes('curl '))) {
            assert.ok(/curl -[A-Za-z]*f[A-Za-z]*S/.test(line), `curl must fail on HTTP errors: ${line}`);
        }
        assert.ok(!/http:\/\//.test(script), 'no plain http URLs');
        const urls = script.match(/https:\/\/[^\s"']+/g) ?? [];
        for (const url of urls) {
            assert.ok(url.startsWith('https://github.com/$REPO/'), `unexpected host: ${url}`);
        }
    });

    it('verifies the SHA-256 digest before installing', () => {
        const verify = lines.findIndex((line) => line.includes('sha256sum -c -'));
        const install = lines.findIndex((line) => line.includes('dpkg -i'));
        assert.ok(verify >= 0, 'expected sha256sum -c');
        assert.ok(install > verify, 'dpkg -i must run after the digest check');
        assert.ok(lines[verify].includes('grep " ${DEB_NAME}\\$" SHA256SUMS.txt'));
    });

    it('matches the asset names produced by the release workflows', () => {
        const release = read('.github/workflows/release.yml');
        const linux = read('.github/workflows/build-linux.yml');
        assert.ok(script.includes('DEB_NAME="HyperYap_amd64.deb"'));
        assert.ok(linux.includes('HyperYap_amd64.deb'));
        assert.ok(release.includes('sha256sum * > SHA256SUMS.txt'));
        assert.ok(script.includes('/SHA256SUMS.txt"'));
    });

    it('targets the public release repository', () => {
        assert.ok(script.includes('REPO="avalonreset/legends-hyperyap"'));
    });
});

describe('check_release.py doctor contract', () => {
    const doctor = read('scripts/check_release.py');

    function requiredFiles(): string[] {
        const block = doctor.match(/REQUIRED_FILES = \[([\s\S]*?)\]/);
        assert.ok(block, 'REQUIRED_FILES list not found');
        return (block[1].match(/"([^"]+)"/g) ?? []).map((entry) => entry.slice(1, -1));
    }

    it('lists required files that all exist in the repo', () => {
        const files = requiredFiles();
        assert.ok(files.length >= 20, `expected a full list, got ${files.length}`);
        for (const rel of files) {
            assert.ok(fs.existsSync(path.join(REPO_ROOT, rel)), `missing ${rel}`);
        }
    });

    it('covers install-critical manifests', () => {
        const files = requiredFiles();
        for (const rel of [
            'package.json',
            'src-tauri/Cargo.toml',
            'src-tauri/tauri.conf.json',
            'hotkeys/Cargo.toml',
            'routes.json',
        ]) {
            assert.ok(files.includes(rel), `doctor must require ${rel}`);
        }
    });

    it('keeps package, tauri and hotkeys versions in lockstep', () => {
        const pkg = JSON.parse(read('package.json')) as { version: string };
        const tauri = JSON.parse(read('src-tauri/tauri.conf.json')) as { version: string };
        const cargo = read('src-tauri/Cargo.toml').match(/^version\s*=\s*"([^"]+)"/m);
        const hotkeys = read('hotkeys/Cargo.toml').match(/^version\s*=\s*"([^"]+)"/m);
        assert.ok(cargo && hotkeys);
        assert.equal(tauri.version, pkg.version);
        assert.equal(cargo[1], pkg.version);
        assert.equal(hotkeys[1], pkg.version);
    });
});
