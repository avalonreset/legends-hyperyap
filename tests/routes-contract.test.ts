import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(TEST_DIR, '..');

interface RouteCommandEntry {
    command: string;
    category: string;
    cost: string;
    tags: string[];
}

interface HttpEndpointEntry {
    method: string;
    path: string;
    cost: string;
    tags: string[];
}

interface AsrAllowlistRouteEntry {
    id: string;
    family: string;
    languages: string;
    default: boolean;
    ambient_equivalent: string | null;
    required_files: string[];
    cost: string;
    tags: string[];
}

interface RoutesCatalog {
    schema_version: string;
    module: string;
    version: string;
    cost_model: {
        local_inference: string;
        tags: string[];
    };
    default_asr_model: {
        id: string;
        huggingface_revision: string;
        languages: string;
        cost: string;
        tags: string[];
    };
    asr_allowlist: AsrAllowlistRouteEntry[];
    http_api: {
        enabled_by_default: boolean;
        bind_host: string;
        default_port: number;
        docs: string;
        endpoints: HttpEndpointEntry[];
    };
    tauri_commands: RouteCommandEntry[];
}

function loadRoutes(): RoutesCatalog {
    const raw = fs.readFileSync(path.join(REPO_ROOT, 'routes.json'), 'utf8');
    return JSON.parse(raw) as RoutesCatalog;
}

function extractRegisteredTauriCommands(): string[] {
    const libRs = fs.readFileSync(path.join(REPO_ROOT, 'src-tauri', 'src', 'lib.rs'), 'utf8');
    const match = /tauri::generate_handler!\[([\s\S]*?)\]/.exec(libRs);
    assert.ok(match !== null, 'Expected tauri::generate_handler![...] in src-tauri/src/lib.rs');
    return match[1]
        .split(',')
        .map((entry) => entry.trim())
        .filter((entry) => entry.length > 0);
}

describe('routes.json contract', () => {
    it('matches package.json version and declares $0 local inference metadata', () => {
        const routes = loadRoutes();
        const pkg = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'package.json'), 'utf8')) as {
            name: string;
            version: string;
        };

        assert.equal(routes.module, pkg.name);
        assert.equal(routes.version, pkg.version);
        assert.equal(routes.cost_model.local_inference, '$0');
        assert.equal(routes.cost_model.tags.includes('$0-local-inference'), true);
        assert.equal(routes.default_asr_model.id, 'parakeet-tdt-0.6b-v2-smcleod-int8');
        assert.equal(routes.default_asr_model.languages, 'en');
        assert.equal(routes.default_asr_model.cost, '$0');
    });

    it('documents localhost /api/transcribe endpoint with loopback security and $0 tags', () => {
        const routes = loadRoutes();
        assert.equal(routes.http_api.enabled_by_default, false);
        assert.equal(routes.http_api.bind_host, '127.0.0.1');
        assert.equal(routes.http_api.default_port, 4800);
        assert.equal(fs.existsSync(path.join(REPO_ROOT, routes.http_api.docs)), true);

        const transcribe = routes.http_api.endpoints.find((ep) => ep.path === '/api/transcribe');
        assert.ok(transcribe !== undefined, 'Expected /api/transcribe endpoint in routes.json');
        assert.equal(transcribe.method, 'POST');
        assert.equal(transcribe.cost, '$0');
        assert.equal(transcribe.tags.includes('$0-local-inference'), true);
    });

    it('catalogs every Tauri IPC command registered in src-tauri/src/lib.rs', () => {
        const routes = loadRoutes();
        const registered = extractRegisteredTauriCommands();
        const cataloged = routes.tauri_commands.map((entry) => entry.command);

        assert.deepEqual(cataloged, registered);
        assert.equal(new Set(cataloged).size, cataloged.length);
    });

    it('documents Parakeet v2 and v3 shared ASR allowlist parity', () => {
        const routes = loadRoutes();
        const ids = routes.asr_allowlist.map((entry) => entry.id);
        assert.equal(ids.includes('parakeet-tdt-0.6b-v2-smcleod-int8'), true);
        assert.equal(ids.includes('parakeet-tdt-0.6b-v3-int8'), true);

        const v2 = routes.asr_allowlist.find((entry) => entry.id === 'parakeet-tdt-0.6b-v2-smcleod-int8');
        const v3 = routes.asr_allowlist.find((entry) => entry.id === 'parakeet-tdt-0.6b-v3-int8');
        assert.equal(v2?.ambient_equivalent, 'nvidia/parakeet-tdt-0.6b-v2');
        assert.equal(v3?.ambient_equivalent, 'nvidia/parakeet-tdt-0.6b-v3');
    });
});
