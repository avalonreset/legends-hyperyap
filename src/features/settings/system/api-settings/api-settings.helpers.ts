export const DEFAULT_LOCAL_API_PORT = 4800;
export const MIN_LOCAL_API_PORT = 1024;
export const MAX_LOCAL_API_PORT = 65535;
export const LOCAL_API_HOST = '127.0.0.1';
export const TRANSCRIBE_ENDPOINT_PATH = '/api/transcribe';

export interface LocalApiTranscriptionSuccess {
    ok: true;
    text: string;
}

export interface LocalApiTranscriptionError {
    ok: false;
    error: string;
}

export type LocalApiTranscriptionResult = LocalApiTranscriptionSuccess | LocalApiTranscriptionError;

export function isValidApiPort(port: number): boolean {
    return Number.isInteger(port) && port >= MIN_LOCAL_API_PORT && port <= MAX_LOCAL_API_PORT;
}

export function normalizeApiPort(port: number | null | undefined, fallback: number = DEFAULT_LOCAL_API_PORT): number {
    if (typeof port === 'number' && isValidApiPort(port)) {
        return port;
    }
    return fallback;
}

export function isLoopbackHost(host: string): boolean {
    const normalized = host.trim().toLowerCase();
    if (normalized === '127.0.0.1' || normalized === 'localhost') {
        return true;
    }
    const match = /^(127\.0\.0\.1|localhost):(\d{1,5})$/.exec(normalized);
    if (match === null) {
        return false;
    }
    const parsedPort = Number(match[2]);
    return isValidApiPort(parsedPort);
}

export function buildTranscribeUrl(port: number, host: string = LOCAL_API_HOST): string {
    if (!isValidApiPort(port)) {
        throw new RangeError(
            `Local API port must be an integer between ${MIN_LOCAL_API_PORT} and ${MAX_LOCAL_API_PORT}`
        );
    }
    const normalizedHost = host.trim().toLowerCase();
    if (normalizedHost !== '127.0.0.1' && normalizedHost !== 'localhost') {
        throw new Error('Local API host must be 127.0.0.1 or localhost');
    }
    return `http://${normalizedHost}:${port}${TRANSCRIBE_ENDPOINT_PATH}`;
}

export function buildBearerAuthHeader(token: string): string {
    const trimmed = token.trim();
    if (trimmed.length === 0) {
        throw new Error('API bearer token must not be empty');
    }
    return `Bearer ${trimmed}`;
}

export function parseTranscribeResponse(payload: unknown): LocalApiTranscriptionResult {
    if (typeof payload !== 'object' || payload === null) {
        return { ok: false, error: 'Invalid transcription response payload' };
    }
    const record = payload as Record<string, unknown>;
    if (typeof record.text === 'string') {
        return { ok: true, text: record.text };
    }
    if (typeof record.error === 'string' && record.error.trim().length > 0) {
        return { ok: false, error: record.error };
    }
    return { ok: false, error: 'Missing text field in transcription response' };
}

export function buildCurlTranscribeExample(port: number): string {
    const safePort = normalizeApiPort(port);
    return `curl -X POST ${buildTranscribeUrl(safePort, 'localhost')} -H "Authorization: Bearer <api_token>" -F "audio=@audio.wav;type=audio/wav"`;
}
