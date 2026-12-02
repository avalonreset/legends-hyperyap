import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import {
    buildBearerAuthHeader,
    buildCurlTranscribeExample,
    buildTranscribeUrl,
    DEFAULT_LOCAL_API_PORT,
    isLoopbackHost,
    isValidApiPort,
    MAX_LOCAL_API_PORT,
    MIN_LOCAL_API_PORT,
    normalizeApiPort,
    parseTranscribeResponse,
} from '../src/features/settings/system/api-settings/api-settings.helpers.ts';

describe('api-settings.helpers', () => {
    it('validates and normalizes local API port bounds', () => {
        assert.equal(isValidApiPort(MIN_LOCAL_API_PORT), true);
        assert.equal(isValidApiPort(DEFAULT_LOCAL_API_PORT), true);
        assert.equal(isValidApiPort(MAX_LOCAL_API_PORT), true);
        assert.equal(isValidApiPort(1023), false);
        assert.equal(isValidApiPort(65536), false);
        assert.equal(isValidApiPort(4800.5), false);
        assert.equal(isValidApiPort(Number.NaN), false);

        assert.equal(normalizeApiPort(5123), 5123);
        assert.equal(normalizeApiPort(80), DEFAULT_LOCAL_API_PORT);
        assert.equal(normalizeApiPort(null), DEFAULT_LOCAL_API_PORT);
        assert.equal(normalizeApiPort(undefined, 4900), 4900);
    });

    it('enforces loopback-only Host validation against DNS rebinding', () => {
        assert.equal(isLoopbackHost('127.0.0.1'), true);
        assert.equal(isLoopbackHost('localhost'), true);
        assert.equal(isLoopbackHost('127.0.0.1:4800'), true);
        assert.equal(isLoopbackHost('LOCALHOST:4800'), true);
        assert.equal(isLoopbackHost('0.0.0.0:4800'), false);
        assert.equal(isLoopbackHost('attacker.example:4800'), false);
        assert.equal(isLoopbackHost('127.0.0.1:80'), false);
    });

    it('builds validated loopback transcription URLs and Bearer headers', () => {
        assert.equal(buildTranscribeUrl(4800), 'http://127.0.0.1:4800/api/transcribe');
        assert.equal(buildTranscribeUrl(4801, 'localhost'), 'http://localhost:4801/api/transcribe');
        assert.throws(() => buildTranscribeUrl(80), RangeError);
        assert.throws(() => buildTranscribeUrl(4800, '192.168.1.5'), Error);

        assert.equal(buildBearerAuthHeader('  tok-123  '), 'Bearer tok-123');
        assert.throws(() => buildBearerAuthHeader('   '), Error);

        const curlExample = buildCurlTranscribeExample(4800);
        assert.equal(curlExample.includes('http://localhost:4800/api/transcribe'), true);
        assert.equal(curlExample.includes('Authorization: Bearer <api_token>'), true);
    });

    it('parses transcription API responses strictly without unsafe casts', () => {
        assert.deepEqual(parseTranscribeResponse({ text: 'hello world' }), {
            ok: true,
            text: 'hello world',
        });
        assert.deepEqual(parseTranscribeResponse({ error: 'Invalid API bearer token' }), {
            ok: false,
            error: 'Invalid API bearer token',
        });
        assert.deepEqual(parseTranscribeResponse(null), {
            ok: false,
            error: 'Invalid transcription response payload',
        });
        assert.deepEqual(parseTranscribeResponse({ status: 'unknown' }), {
            ok: false,
            error: 'Missing text field in transcription response',
        });
    });
});
