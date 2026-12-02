declare module 'node:test' {
    export function describe(name: string, fn: () => void | Promise<void>): void;
    export function it(name: string, fn: () => void | Promise<void>): void;
}

declare module 'node:assert/strict' {
    interface StrictAssert {
        equal<T>(actual: unknown, expected: T, message?: string | Error): asserts actual is T;
        deepEqual<T>(actual: unknown, expected: T, message?: string | Error): asserts actual is T;
        ok(value: unknown, message?: string | Error): asserts value;
        throws(block: () => unknown, error?: unknown, message?: string | Error): void;
    }
    const assert: StrictAssert;
    export default assert;
}

declare module 'node:fs' {
    interface NodeFs {
        readFileSync(path: string, encoding: 'utf8'): string;
        existsSync(path: string): boolean;
    }
    const fs: NodeFs;
    export default fs;
}

declare module 'node:path' {
    interface NodePath {
        dirname(path: string): string;
        resolve(...paths: string[]): string;
        join(...paths: string[]): string;
    }
    const path: NodePath;
    export default path;
}

declare module 'node:url' {
    export function fileURLToPath(url: string | URL): string;
}
