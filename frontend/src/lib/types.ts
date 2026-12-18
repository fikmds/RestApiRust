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
  plugin: string;
  category: string;
  summary: string;
  description: string;
  params: ParamDef[];
}

export interface CatalogData {
  total: number;
  endpoints: EndpointMeta[];
}

export interface ApiInfo {
  name: string;
  version: string;
  mode?: string;
  description: string;
  total_endpoints?: number;
  categories?: string[];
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

export interface FieldError {
  field: string;
  code: string;
  message: string;
}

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

// ---------------------------------------------------------------------------
// All-in-One Studio Data Types
// ---------------------------------------------------------------------------

export interface TikTokResult {
  platform: string;
  id: string | null;
  title: string;
  region: string | null;
  duration_secs: number | null;
  cover: string | null;
  author: {
    nickname: string | null;
    unique_id: string | null;
    avatar: string | null;
  };
  media: {
    video_no_watermark: string | null;
    video_hd: string | null;
    video_watermark: string | null;
    audio_mp3: string | null;
    images: string[];
  };
  stats: {
    plays: number;
    likes: number;
    comments: number;
    shares: number;
  } | null;
  source: string;
  note?: string;
}

export interface YouTubeResult {
  platform: string;
  video_id: string;
  title: string;
  channel: string;
  channel_url: string | null;
  watch_url: string;
  embed_url: string;
  duration_secs: number | null;
  view_count: number | null;
  is_live: boolean | null;
  short_description: string | null;
  keywords: string[];
  thumbnails: {
    default: string;
    mq: string;
    hq: string;
    sd: string;
    maxres: string;
  };
  direct_formats: {
    itag: number;
    mime_type: string;
    quality_label: string | null;
    bitrate: number | null;
    content_length: string | null;
    url: string;
  }[];
  note?: string;
}

export interface ExtractResult {
  kind: 'html_page' | 'direct_file';
  initial_url: string;
  final_url: string;
  status: number;
  content_type: string | null;
  content_length: number | null;
  filename: string | null;
  title: string | null;
  description: string | null;
  site_name: string | null;
  canonical_url: string | null;
  og_image: string | null;
  og_video: string | null;
  media: {
    videos: string[];
    audios: string[];
    images: string[];
    files: { url: string; extension: string; label: string | null }[];
  };
  redirects: string[];
}

export interface ProbeResult {
  initial_url: string;
  final_url: string;
  status: number;
  content_type: string | null;
  content_length: number | null;
  filename: string | null;
  accept_ranges: string | null;
  etag: string | null;
  last_modified: string | null;
  redirects: string[];
}

export interface WikipediaSearchResult {
  query: string;
  lang: string;
  total_hits: number;
  items: {
    title: string;
    page_id: number;
    snippet: string;
    word_count: number;
    timestamp: string | null;
    url: string;
  }[];
}

export interface GitHubSearchResult {
  query: string;
  sort: string;
  total_count: number;
  items: {
    full_name: string;
    description: string | null;
    html_url: string;
    homepage: string | null;
    language: string | null;
    stars: number;
    forks: number;
    open_issues: number;
    license: string | null;
    topics: string[];
    updated_at: string | null;
    owner_login: string | null;
    owner_avatar: string | null;
  }[];
}

export interface CratesSearchResult {
  query: string;
  total: number;
  crates: {
    name: string;
    max_version: string;
    description: string | null;
    downloads: number;
    recent_downloads: number | null;
    repository: string | null;
    documentation: string | null;
    homepage: string | null;
    updated_at: string | null;
    crates_io_url: string;
  }[];
}

export interface MusicSearchResult {
  query: string;
  media: string;
  total: number;
  results: {
    kind: string | null;
    track_name: string;
    artist_name: string;
    collection_name: string | null;
    genre: string | null;
    release_date: string | null;
    duration_ms: number | null;
    preview_url: string | null;
    artwork_url: string | null;
    track_view_url: string | null;
  }[];
}

export interface BookSearchResult {
  query: string;
  num_found: number;
  books: {
    title: string;
    authors: string[];
    first_publish_year: number | null;
    edition_count: number | null;
    isbn: string | null;
    cover_url: string | null;
    url: string;
  }[];
}

export interface DictionaryResult {
  word: string;
  phonetic: string | null;
  audio_url: string | null;
  source_urls: string[];
  meanings: {
    part_of_speech: string;
    synonyms: string[];
    definitions: { definition: string; example: string | null }[];
  }[];
}

export interface FactsSearchResult {
  query: string;
  lang: string;
  category: string | null;
  total_local: number;
  total_wiki: number;
  wiki_status: string;
  local_facts: {
    id: string;
    title: string;
    fact: string;
    category: string;
    lang: string;
    tags: string[];
    source: string;
    origin: string;
  }[];
  wiki_facts: {
    title: string;
    extract: string;
    description: string | null;
    thumbnail: string | null;
    url: string;
    lang: string;
  }[];
}

export interface RandomFactResult {
  id: string;
  title: string;
  fact: string;
  category: string;
  lang: string;
  source: string;
  source_url: string | null;
  origin: string;
}

export interface OnThisDayResult {
  month: number;
  day: number;
  kind: string;
  lang: string;
  total: number;
  entries: {
    year: number | null;
    text: string;
    pages: {
      title: string;
      description: string | null;
      thumbnail: string | null;
      url: string | null;
    }[];
  }[];
}

export interface QuotesResult {
  query: string | null;
  lang: string;
  total: number;
  quotes: {
    text: string;
    author: string;
    lang: string;
    category: string;
    origin: string;
  }[];
}

export interface QrJsonResult {
  text: string;
  size: number;
  modules: number;
  svg: string;
  svg_data_uri: string;
  ascii: string;
}

export interface HashResult {
  algorithm: string;
  byte_length: number;
  digests: Record<string, { hex: string; base64: string }>;
}

export interface EncodeResult {
  mode: string;
  input_length: number;
  output: unknown;
}

export interface PasswordResult {
  format: string;
  count: number;
  entropy_bits: number;
  items: string[];
}

export interface TextResult {
  operation: string;
  stats: {
    chars: number;
    chars_no_spaces: number;
    bytes: number;
    words: number;
    lines: number;
    sentences: number;
    reading_time_seconds: number;
  };
  slug: string;
  cases: {
    lowercase: string;
    uppercase: string;
    title_case: string;
    snake_case: string;
    kebab_case: string;
    camel_case: string;
  };
  cleaned: string;
}

export interface TimeResult {
  input: string;
  unix_seconds: number;
  unix_millis: number;
  iso_utc: string;
  wib: string;
  wita: string;
  wit: string;
  weekday: string;
  is_leap_year: boolean;
}

export type StudioTab =
  | 'downloader'
  | 'search'
  | 'facts'
  | 'tools'
  | 'items'
  | 'explorer';
