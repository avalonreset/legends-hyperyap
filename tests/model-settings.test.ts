import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import type { AsrModelInfo } from '../src/features/settings/settings.types.ts';
import {
    canSelectModel,
    DEFAULT_ASR_MODEL_ID,
    findSelectedModel,
    formatModelOptionLabel,
    getInstalledModels,
    isAllowlistedAsrModelId,
    isSafeModelId,
    PARAKEET_V3_MULTILINGUAL_MODEL_ID,
    resolveActiveModelId,
    SHARED_ASR_MODEL_ALLOWLIST,
    UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID,
} from '../src/features/settings/system/model-settings/model-settings.helpers.ts';

const SAMPLE_MODELS: AsrModelInfo[] = [
    {
        id: DEFAULT_ASR_MODEL_ID,
        name: 'Parakeet TDT 0.6B v2 INT8 (English)',
        path: '/resources/parakeet-tdt-0.6b-v2-smcleod-int8',
        source: '/resources',
        selected: true,
        available: true,
    },
    {
        id: PARAKEET_V3_MULTILINGUAL_MODEL_ID,
        name: 'Parakeet TDT 0.6B v3 INT8 (Multilingual)',
        path: '',
        source: 'expected',
        selected: false,
        available: false,
    },
    {
        id: UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID,
        name: 'Parakeet Unified EN 0.6B SmoothQuant INT8',
        path: '/resources/parakeet-unified-en-0.6b-smoothquant-pilot-int8',
        source: '/resources',
        selected: false,
        available: true,
    },
];

describe('model-settings.helpers', () => {
    it('rejects empty and path-traversal model identifiers', () => {
        assert.equal(isSafeModelId(DEFAULT_ASR_MODEL_ID), true);
        assert.equal(isSafeModelId(''), false);
        assert.equal(isSafeModelId('   '), false);
        assert.equal(isSafeModelId('../etc/passwd'), false);
        assert.equal(isSafeModelId('nested/model'), false);
        assert.equal(isSafeModelId('nested\\model'), false);
    });

    it('finds installed and selectable models accurately', () => {
        assert.equal(findSelectedModel(SAMPLE_MODELS, DEFAULT_ASR_MODEL_ID)?.available, true);
        assert.equal(findSelectedModel(SAMPLE_MODELS, 'missing-model'), undefined);

        const installed = getInstalledModels(SAMPLE_MODELS);
        assert.deepEqual(
            installed.map((model) => model.id),
            [DEFAULT_ASR_MODEL_ID, UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID]
        );

        assert.equal(canSelectModel(SAMPLE_MODELS, DEFAULT_ASR_MODEL_ID), true);
        assert.equal(canSelectModel(SAMPLE_MODELS, PARAKEET_V3_MULTILINGUAL_MODEL_ID), false);
        assert.equal(canSelectModel(SAMPLE_MODELS, '../escape'), false);

        const withUntrustedModel: AsrModelInfo[] = [
            ...SAMPLE_MODELS,
            {
                id: 'untrusted-custom-onnx',
                name: 'Untrusted Custom ONNX',
                path: '/resources/untrusted-custom-onnx',
                source: '/resources',
                selected: false,
                available: true,
            },
        ];
        assert.equal(canSelectModel(withUntrustedModel, 'untrusted-custom-onnx'), false);
    });

    it('resolves active model ID with deterministic fallback order', () => {
        assert.equal(
            resolveActiveModelId(SAMPLE_MODELS, UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID),
            UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID
        );
        assert.equal(resolveActiveModelId(SAMPLE_MODELS, ''), DEFAULT_ASR_MODEL_ID);
        assert.equal(resolveActiveModelId([], ''), DEFAULT_ASR_MODEL_ID);

        const unselectedInstalled: AsrModelInfo[] = [
            {
                ...SAMPLE_MODELS[1],
                selected: false,
                available: false,
            },
            {
                ...SAMPLE_MODELS[2],
                selected: false,
                available: true,
            },
        ];
        assert.equal(resolveActiveModelId(unselectedInstalled, 'unknown'), UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID);
    });

    it('formats available and uninstalled model labels', () => {
        const formatter = (name: string) => `${name} (not installed)`;
        assert.equal(formatModelOptionLabel(SAMPLE_MODELS[0], formatter), 'Parakeet TDT 0.6B v2 INT8 (English)');
        assert.equal(
            formatModelOptionLabel(SAMPLE_MODELS[1], formatter),
            'Parakeet TDT 0.6B v3 INT8 (Multilingual) (not installed)'
        );
    });

    it('exposes shared Parakeet v2/v3 allowlist metadata', () => {
        assert.equal(SHARED_ASR_MODEL_ALLOWLIST.length, 3);
        assert.equal(isAllowlistedAsrModelId(DEFAULT_ASR_MODEL_ID), true);
        assert.equal(isAllowlistedAsrModelId(PARAKEET_V3_MULTILINGUAL_MODEL_ID), true);
        assert.equal(isAllowlistedAsrModelId('untrusted/custom-asr'), false);
    });
});
