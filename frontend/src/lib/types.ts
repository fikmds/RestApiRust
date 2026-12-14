export type ParamLocation = 'path' | 'query' | 'header' | 'body';
export type ParamType =
  | 'string'
  | 'integer'
  | 'number'
  | 'boolean'
  | 'object'
  | 'array';

export interface ParamDef {
  name: string;
  location: ParamLocation;
  type: ParamType;
  required: boolean;
  description: string;
  example?: unknown;
  default?: unknown;
}

export interface EndpointMeta {
  method: string;
  path: string;
  /** Plugin pemilik endpoint. */
  plugin: string;
  /**
   * Kategori katalog endpoint (filter `category` di GET /api/endpoints).
   * Default-nya nama plugin, tapi bisa beda bila plugin mengelompokkan
   * endpointnya ke kategori lain.
   */
  category: string;
  summary: string;
  description: string;
  params: ParamDef[];
}

/** Data GET /api/endpoints. */
export interface CatalogData {
  total: number;
  endpoints: EndpointMeta[];
}

/**
 * Data GET /api (info API). Root `/` adalah frontend ini, bukan info API;
 * `frontend_url` menunjuk balik ke `/`.
 */
export interface ApiInfo {
  name: string;
  version: string;
  description: string;
  endpoints_url: string;
  health_url: string;
  frontend_url: string;
}

export interface HealthData {
  status: string;
  version: string;
}

export interface Item {
  id: number;
  name: string;
  description: string | null;
  quantity: number;
  tags: string[];
  created_at: number;
  updated_at: number;
}

export interface Pagination {
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
}

export interface Envelope<T> {
  success: boolean;
  data: T;
  meta?: { pagination?: Pagination };
}

/** Satu error validasi per field dari `error.details.errors`. */
export interface FieldError {
  field: string;
  code: string;
  message: string;
}

/**
 * Rincian error yang dikenal backend. `errors` untuk validasi per field,
 * `allow` untuk 405, sisanya untuk 429 rate limit / 503 sibuk (header
 * `Retry-After` dan `X-RateLimit-*` menyertai respons yang sama).
 */
export interface ErrorDetails {
  errors?: FieldError[];
  allow?: string[];
  retry_after_seconds?: number;
  limit?: number;
  window_seconds?: number;
  [key: string]: unknown;
}

export interface ErrorEnvelope {
  success: false;
  error: { code: string; message: string; details?: ErrorDetails };
}
