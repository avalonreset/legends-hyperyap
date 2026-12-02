import type { AsrModelInfo } from '../../settings.types.ts';

export const DEFAULT_ASR_MODEL_ID = 'parakeet-tdt-0.6b-v2-smcleod-int8';
export const UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID = 'parakeet-unified-en-0.6b-smoothquant-pilot-int8';
export const PARAKEET_V3_MULTILINGUAL_MODEL_ID = 'parakeet-tdt-0.6b-v3-int8';

export interface AsrAllowlistEntry {
    id: string;
    family: 'parakeet-v2' | 'parakeet-v3' | 'parakeet-unified-en';
    runtime: 'onnx-int8';
    languages: string;
    ambientEquivalent: string | null;
}

export const SHARED_ASR_MODEL_ALLOWLIST: readonly AsrAllowlistEntry[] = [
    {
        id: DEFAULT_ASR_MODEL_ID,
        family: 'parakeet-v2',
        runtime: 'onnx-int8',
        languages: 'en',
        ambientEquivalent: 'nvidia/parakeet-tdt-0.6b-v2',
    },
    {
        id: PARAKEET_V3_MULTILINGUAL_MODEL_ID,
        family: 'parakeet-v3',
        runtime: 'onnx-int8',
        languages: 'multilingual',
        ambientEquivalent: 'nvidia/parakeet-tdt-0.6b-v3',
    },
    {
        id: UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID,
        family: 'parakeet-unified-en',
        runtime: 'onnx-int8',
        languages: 'en',
        ambientEquivalent: null,
    },
];

export function isSafeModelId(modelId: string): boolean {
    const trimmed = modelId.trim();
    if (trimmed.length === 0) {
        return false;
    }
    if (trimmed.includes('..') || trimmed.includes('/') || trimmed.includes('\\')) {
        return false;
    }
    return true;
}

export function findSelectedModel(models: readonly AsrModelInfo[], selectedId: string): AsrModelInfo | undefined {
    return models.find((model) => model.id === selectedId);
}

export function getInstalledModels(models: readonly AsrModelInfo[]): AsrModelInfo[] {
    return models.filter((model) => model.available === true);
}

export function canSelectModel(models: readonly AsrModelInfo[], modelId: string): boolean {
    if (!isSafeModelId(modelId) || !isAllowlistedAsrModelId(modelId)) {
        return false;
    }
    const target = findSelectedModel(models, modelId.trim());
    return target !== undefined && target.available === true;
}

export function resolveActiveModelId(models: readonly AsrModelInfo[], requestedId: string): string {
    const trimmed = requestedId.trim();
    if (trimmed.length > 0 && findSelectedModel(models, trimmed) !== undefined) {
        return trimmed;
    }
    const flagged = models.find((model) => model.selected === true);
    if (flagged !== undefined) {
        return flagged.id;
    }
    const firstInstalled = getInstalledModels(models)[0];
    if (firstInstalled !== undefined) {
        return firstInstalled.id;
    }
    return DEFAULT_ASR_MODEL_ID;
}

export function formatModelOptionLabel(model: AsrModelInfo, formatNotInstalled: (name: string) => string): string {
    if (model.available === true) {
        return model.name;
    }
    return formatNotInstalled(model.name);
}

export function isAllowlistedAsrModelId(modelId: string): boolean {
    const trimmed = modelId.trim();
    return SHARED_ASR_MODEL_ALLOWLIST.some((entry) => entry.id === trimmed);
}
