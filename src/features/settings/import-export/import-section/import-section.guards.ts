export interface GuardedLlmMode {
    name: string;
    prompt: string;
    model: string;
    shortcut: string;
    provider: 'local' | 'remote';
    wake_word: string;
}

export interface GuardedLlmConnectSettings {
    url: string;
    model: string;
    prompt: string;
    modes: GuardedLlmMode[];
    active_mode_index: number;
    onboarding_completed: boolean;
    remote_url: string;
    remote_reasoning_effort?: string;
    remote_privacy_acknowledged: boolean;
}

export interface GuardedExportedLlmConnect {
    url?: string;
    remote_url?: string;
    remote_reasoning_effort?: string;
    remote_privacy_acknowledged?: boolean;
    onboarding_completed?: boolean;
    modes: GuardedLlmMode[];
    active_mode_index: number;
}

export interface PreparedLlmImportResult {
    settings: GuardedLlmConnectSettings;
    skipped: number;
}

const LOOPBACK_IPV4_PATTERN =
    /^127\.(25[0-5]|2[0-4]\d|1?\d?\d)\.(25[0-5]|2[0-4]\d|1?\d?\d)\.(25[0-5]|2[0-4]\d|1?\d?\d)$/;

export function isLoopbackLlmUrl(rawUrl: string): boolean {
    const trimmed = rawUrl.trim();
    if (trimmed.length === 0) {
        return true;
    }
    try {
        const parsed = new URL(trimmed);
        const host = parsed.hostname.toLowerCase();
        return host === 'localhost' || host === '::1' || host === '[::1]' || LOOPBACK_IPV4_PATTERN.test(host);
    } catch {
        return false;
    }
}

export function shouldDisableApiFromImport(apiEnabled: boolean | undefined): boolean {
    return apiEnabled === false;
}

export function prepareImportedLlmConnectSettings(
    current: GuardedLlmConnectSettings,
    imported: GuardedExportedLlmConnect,
    strategy: 'replace' | 'merge',
    maxModes: number
): PreparedLlmImportResult {
    let modes: GuardedLlmMode[];
    let activeIndex: number;
    let skipped = 0;

    if (strategy === 'merge') {
        const existingNames = new Set(current.modes.map((m) => m.name.toLowerCase()));
        modes = [...current.modes];
        for (const mode of imported.modes) {
            if (existingNames.has(mode.name.toLowerCase())) {
                continue;
            }
            if (modes.length >= maxModes) {
                skipped++;
                continue;
            }
            modes.push(mode);
        }
        activeIndex = current.active_mode_index;
    } else {
        modes = imported.modes;
        activeIndex = imported.active_mode_index;
    }

    const importedUrl = imported.url ?? '';
    const importedRemoteUrl = imported.remote_url ?? '';

    const url =
        strategy === 'merge'
            ? importedUrl.trim().length > 0
                ? importedUrl
                : current.url
            : (imported.url ?? current.url);

    const remoteUrl =
        strategy === 'merge'
            ? importedRemoteUrl.trim().length > 0
                ? importedRemoteUrl
                : current.remote_url
            : (imported.remote_url ?? current.remote_url);

    const trimmedRemote = remoteUrl.trim();
    const trimmedImportedRemote = importedRemoteUrl.trim();
    const trimmedCurrentRemote = current.remote_url.trim();
    const setsOrChangesRemote =
        strategy === 'replace'
            ? trimmedRemote.length > 0
            : trimmedImportedRemote.length > 0 && trimmedImportedRemote !== trimmedCurrentRemote;
    const usesNonLoopbackLocal = !isLoopbackLlmUrl(url);

    // Never allow an imported .hyperyap profile to elevate remote_privacy_acknowledged to true,
    // and force false whenever a remote_url or non-loopback local url is introduced or changed.
    const remotePrivacyAcknowledged =
        setsOrChangesRemote || usesNonLoopbackLocal ? false : current.remote_privacy_acknowledged;

    const importedEffort = imported.remote_reasoning_effort ?? '';
    const remoteReasoningEffort =
        strategy === 'merge'
            ? importedEffort.trim().length > 0
                ? importedEffort
                : (current.remote_reasoning_effort ?? '')
            : (imported.remote_reasoning_effort ?? '');

    return {
        settings: {
            url,
            remote_url: remoteUrl,
            remote_reasoning_effort: remoteReasoningEffort,
            remote_privacy_acknowledged: remotePrivacyAcknowledged,
            onboarding_completed:
                imported.modes.length > 0 ? true : (imported.onboarding_completed ?? current.onboarding_completed),
            modes,
            active_mode_index: activeIndex,
            model: '',
            prompt: '',
        },
        skipped,
    };
}
