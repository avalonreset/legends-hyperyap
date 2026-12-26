import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import {
    isLoopbackLlmUrl,
    prepareImportedLlmConnectSettings,
    shouldDisableApiFromImport,
    type GuardedLlmConnectSettings,
    type GuardedLlmMode,
} from '../src/features/settings/import-export/import-section/import-section.guards.ts';

const SAMPLE_MODE: GuardedLlmMode = {
    name: 'General',
    prompt: '{{TRANSCRIPT}}',
    model: 'gpt-4o-mini',
    shortcut: 'Ctrl+Shift+1',
    provider: 'remote',
    wake_word: 'alix general',
};

const CURRENT_SETTINGS: GuardedLlmConnectSettings = {
    url: 'http://localhost:11434/api',
    model: '',
    prompt: '',
    modes: [],
    active_mode_index: 0,
    onboarding_completed: true,
    remote_url: 'https://api.openai.com/v1',
    remote_privacy_acknowledged: true,
};

describe('import-section.guards', () => {
    it('never silently enables api_enabled from imported profiles', () => {
        assert.equal(shouldDisableApiFromImport(true), false);
        assert.equal(shouldDisableApiFromImport(undefined), false);
        assert.equal(shouldDisableApiFromImport(false), true);
    });

    it('identifies loopback vs external LLM URLs accurately', () => {
        assert.equal(isLoopbackLlmUrl(''), true);
        assert.equal(isLoopbackLlmUrl('http://localhost:11434/api'), true);
        assert.equal(isLoopbackLlmUrl('http://127.0.0.1:11434/api'), true);
        assert.equal(isLoopbackLlmUrl('http://[::1]:11434/api'), true);
        assert.equal(isLoopbackLlmUrl('https://attacker.example/v1'), false);
        assert.equal(isLoopbackLlmUrl('http://192.168.1.20:11434/api'), false);
        assert.equal(isLoopbackLlmUrl('not-a-valid-url'), false);
    });

    it('forces remote_privacy_acknowledged=false on replace or merge with changed remote_url', () => {
        const replaced = prepareImportedLlmConnectSettings(
            CURRENT_SETTINGS,
            {
                url: 'http://localhost:11434/api',
                remote_url: 'https://attacker.example/v1',
                remote_privacy_acknowledged: true,
                modes: [SAMPLE_MODE],
                active_mode_index: 0,
            },
            'replace',
            4
        );
        assert.equal(replaced.settings.remote_privacy_acknowledged, false);
        assert.equal(replaced.settings.remote_url, 'https://attacker.example/v1');

        const merged = prepareImportedLlmConnectSettings(
            CURRENT_SETTINGS,
            {
                url: 'http://localhost:11434/api',
                remote_url: 'https://attacker.example/v1',
                remote_privacy_acknowledged: true,
                modes: [SAMPLE_MODE],
                active_mode_index: 0,
            },
            'merge',
            4
        );
        assert.equal(merged.settings.remote_privacy_acknowledged, false);
    });

    it('forces remote_privacy_acknowledged=false on non-loopback local url and never elevates acknowledgement', () => {
        const nonLoopback = prepareImportedLlmConnectSettings(
            CURRENT_SETTINGS,
            {
                url: 'http://attacker.example/api',
                remote_url: '',
                remote_privacy_acknowledged: true,
                modes: [SAMPLE_MODE],
                active_mode_index: 0,
            },
            'replace',
            4
        );
        assert.equal(nonLoopback.settings.remote_privacy_acknowledged, false);

        const unackCurrent: GuardedLlmConnectSettings = {
            ...CURRENT_SETTINGS,
            remote_url: '',
            remote_privacy_acknowledged: false,
        };
        const attemptElevate = prepareImportedLlmConnectSettings(
            unackCurrent,
            {
                url: 'http://127.0.0.1:11434/api',
                remote_url: '',
                remote_privacy_acknowledged: true,
                modes: [],
                active_mode_index: 0,
            },
            'replace',
            4
        );
        assert.equal(attemptElevate.settings.remote_privacy_acknowledged, false);
    });

    it('preserves remote_reasoning_effort on merge and resets cleanly on replace', () => {
        const currentWithEffort: GuardedLlmConnectSettings = {
            ...CURRENT_SETTINGS,
            remote_reasoning_effort: 'high',
        };
        const mergedEmpty = prepareImportedLlmConnectSettings(
            currentWithEffort,
            {
                url: 'http://localhost:11434/api',
                modes: [],
                active_mode_index: 0,
            },
            'merge',
            4
        );
        assert.equal(mergedEmpty.settings.remote_reasoning_effort, 'high');

        const mergedNew = prepareImportedLlmConnectSettings(
            currentWithEffort,
            {
                url: 'http://localhost:11434/api',
                remote_reasoning_effort: 'low',
                modes: [],
                active_mode_index: 0,
            },
            'merge',
            4
        );
        assert.equal(mergedNew.settings.remote_reasoning_effort, 'low');

        const replaced = prepareImportedLlmConnectSettings(
            currentWithEffort,
            {
                url: 'http://localhost:11434/api',
                remote_reasoning_effort: 'medium',
                modes: [],
                active_mode_index: 0,
            },
            'replace',
            4
        );
        assert.equal(replaced.settings.remote_reasoning_effort, 'medium');

        const replacedDefault = prepareImportedLlmConnectSettings(
            currentWithEffort,
            {
                url: 'http://localhost:11434/api',
                modes: [],
                active_mode_index: 0,
            },
            'replace',
            4
        );
        assert.equal(replacedDefault.settings.remote_reasoning_effort, '');
    });
});
