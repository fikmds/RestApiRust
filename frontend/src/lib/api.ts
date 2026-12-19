import type { ErrorEnvelope, FieldError } from './types';

/** Batas baca body respons supaya respons raksasa tidak menghabiskan memori tab. */
export const MAX_RESPONSE_BYTES = 256 * 1024;
export const REQUEST_TIMEOUT_MS = 15_000;

export interface ApiResponse {
  status: number;
  statusText: string;
  headers: [string, string][];
  bodyText: string;
  /** Byte yang benar-benar dibaca (dibatasi MAX_RESPONSE_BYTES). */
  bytesRead: number;
  truncated: boolean;
  durationMs: number;
}

/** Kegagalan sebelum respons HTTP diterima: jaringan putus, timeout, atau dibatalkan. */
export class NetworkError extends Error {
  readonly kind: 'network' | 'timeout' | 'canceled';

  constructor(kind: 'network' | 'timeout' | 'canceled', message: string) {
    super(message);
    this.name = 'NetworkError';
    this.kind = kind;
  }
}

export interface ApiRequestOptions {
  method?: string;
  headers?: Record<string, string>;
  body?: string | undefined;
  timeoutMs?: number;
  /** Sinyal dari pemanggil untuk membatalkan request (mis. tombol Batal). */
  signal?: AbortSignal | undefined;
}

/**
 * Fetch same-origin tanpa kredensial. Redirect dianggap error supaya
 * dashboard tidak diam-diam mengikuti pindah origin. Respons HTTP error
 * (4xx/5xx) tetap dikembalikan sebagai ApiResponse, bukan dilempar;
 * hanya kegagalan jaringan/timeout yang melempar NetworkError.
 */
export async function apiFetch(
  path: string,
  options: ApiRequestOptions = {},
): Promise<ApiResponse> {
  const controller = new AbortController();
  const timeoutMs = options.timeoutMs ?? REQUEST_TIMEOUT_MS;
  let timedOut = false;
  const timer = window.setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, timeoutMs);
  const external = options.signal;
  const onExternalAbort = () => controller.abort();
  if (external) {
    if (external.aborted) controller.abort();
    else external.addEventListener('abort', onExternalAbort, { once: true });
  }
  const cleanup = () => {
    window.clearTimeout(timer);
    external?.removeEventListener('abort', onExternalAbort);
  };
  const abortError = () => {
    const canceled = Boolean(external?.aborted) && !timedOut;
    return new NetworkError(
      canceled ? 'canceled' : 'timeout',
      canceled
        ? 'Permintaan dibatalkan.'
        : `Request melewati batas ${Math.round(timeoutMs / 1000)} detik dan dibatalkan.`,
    );
  };
  const started = performance.now();

  let response: Response;
  try {
    const init: RequestInit = {
      method: options.method ?? 'GET',
      credentials: 'omit',
      redirect: 'error',
      signal: controller.signal,
    };
    if (options.headers) init.headers = options.headers;
    if (options.body !== undefined) init.body = options.body;
    response = await fetch(path, init);
  } catch (error) {
    cleanup();
    if (error instanceof DOMException && error.name === 'AbortError') {
      throw abortError();
    }
    if (controller.signal.aborted) throw abortError();
    throw new NetworkError(
      'network',
      'Tidak bisa menghubungi server. Periksa koneksi lalu coba lagi.',
    );
  }

  const headers: [string, string][] = [];
  response.headers.forEach((value, name) => headers.push([name, value]));
  headers.sort((a, b) => a[0].localeCompare(b[0]));

  let bodyText = '';
  let bytesRead = 0;
  let truncated = false;
  try {
    if (response.body) {
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (!value) continue;
        if (bytesRead + value.byteLength > MAX_RESPONSE_BYTES) {
          const keep = MAX_RESPONSE_BYTES - bytesRead;
          bodyText += decoder.decode(value.subarray(0, keep), {
            stream: true,
          });
          bytesRead = MAX_RESPONSE_BYTES;
          truncated = true;
          await reader.cancel().catch(() => undefined);
          break;
        }
        bytesRead += value.byteLength;
        bodyText += decoder.decode(value, { stream: true });
      }
      bodyText += decoder.decode();
    }
  } catch (error) {
    cleanup();
    if (error instanceof DOMException && error.name === 'AbortError') {
      const canceled = Boolean(external?.aborted) && !timedOut;
      if (canceled) throw new NetworkError('canceled', 'Permintaan dibatalkan.');
      throw new NetworkError(
        'timeout',
        `Membaca respons melewati batas ${Math.round(timeoutMs / 1000)} detik dan dibatalkan.`,
      );
    }
    if (controller.signal.aborted) throw abortError();
    throw new NetworkError(
      'network',
      'Koneksi terputus saat membaca respons server.',
    );
  }
  cleanup();

  return {
    status: response.status,
    statusText: response.statusText,
    headers,
    bodyText,
    bytesRead,
    truncated,
    durationMs: performance.now() - started,
  };
}

/** Parse JSON bila bisa; kembalikan null bila bukan JSON. */
export function parseJson(text: string): unknown {
  if (!text.trim()) return null;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return null;
  }
}

/** Error validasi per field dari `error.details.errors`, bila ada. */
export function fieldErrors(response: ApiResponse): FieldError[] {
  const parsed = parseJson(response.bodyText) as ErrorEnvelope | null;
  const errors = parsed?.error?.details?.errors;
  if (!Array.isArray(errors)) return [];
  return errors.filter(
    (entry): entry is FieldError =>
      typeof entry?.field === 'string' &&
      typeof entry?.code === 'string' &&
      typeof entry?.message === 'string',
  );
}

/**
 * Pesan error dari envelope API, termasuk rincian `details.errors` per
 * field dan jeda retry rate limit bila ada; fallback dari status HTTP.
 */
export function errorMessage(response: ApiResponse): string {
  const parsed = parseJson(response.bodyText) as ErrorEnvelope | null;
  if (parsed && parsed.success === false && parsed.error?.message) {
    let message = `${parsed.error.code}: ${parsed.error.message}`;
    const errors = fieldErrors(response);
    if (errors.length > 0) {
      message += ` (${errors
        .map((entry) => `${entry.field}: ${entry.message}`)
        .join('; ')})`;
    }
    const retryAfter = parsed.error.details?.retry_after_seconds;
    if (typeof retryAfter === 'number') {
      message += ` Coba lagi dalam ${retryAfter} detik.`;
    }
    return message;
  }
  return `Server menjawab HTTP ${response.status}${response.statusText ? ` ${response.statusText}` : ''}.`;
}

export interface RateLimitInfo {
  limit: string | null;
  remaining: string | null;
  /** Epoch detik saat jendela rate limit reset. */
  reset: string | null;
  retryAfter: string | null;
}

/**
 * Header rate limit backend (`X-RateLimit-Limit/Remaining/Reset`, plus
 * `Retry-After` pada 429/503); null bila respons tidak membawanya
 * (mis. rate limit mati atau path bebas limit).
 */
export function rateLimitInfo(response: ApiResponse): RateLimitInfo | null {
  const header = (name: string): string | null =>
    response.headers.find(([key]) => key.toLowerCase() === name)?.[1] ?? null;
  const info: RateLimitInfo = {
    limit: header('x-ratelimit-limit'),
    remaining: header('x-ratelimit-remaining'),
    reset: header('x-ratelimit-reset'),
    retryAfter: header('retry-after'),
  };
  return info.limit || info.remaining || info.reset || info.retryAfter
    ? info
    : null;
}

export function isSuccessStatus(status: number): boolean {
  return status >= 200 && status < 300;
}
