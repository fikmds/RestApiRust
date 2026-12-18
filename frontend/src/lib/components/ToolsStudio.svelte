<script lang="ts">
  import {
    apiFetch,
    errorMessage,
    isSuccessStatus,
    NetworkError,
    parseJson,
    type ApiResponse,
  } from '../api';
  import { copyText, formatNumber, formatSeconds } from '../format';
  import type {
    EncodeResult,
    Envelope,
    HashResult,
    PasswordResult,
    QrJsonResult,
    TextResult,
    TimeResult,
  } from '../types';
  import ApiInspector from './ApiInspector.svelte';

  type ToolMode = 'qr' | 'hash' | 'encode' | 'password' | 'text' | 'time';

  let mode = $state<ToolMode>('qr');
  let loading = $state(false);
  let error = $state('');
  let copyNote = $state('');
  let lastUrl = $state('');
  let lastMethod = $state('GET');
  let lastRequestBody = $state<string | undefined>(undefined);
  let lastResponse = $state<ApiResponse | null>(null);

  // QR
  let qrText = $state('https://rust-lang.org');
  let qrSize = $state(256);
  let qrRes = $state<QrJsonResult | null>(null);

  // Hash
  let hashText = $state('RestApiRust All-in-One');
  let hashAlgorithm = $state('all');
  let hashSecret = $state('');
  let hashRes = $state<HashResult | null>(null);

  // Encode
  let encodeInput = $state('RestApiRust');
  let encodeMode = $state('base64-encode');
  let encodeRes = $state<EncodeResult | null>(null);

  // Password
  let pwFormat = $state('password');
  let pwLength = $state(16);
  let pwCount = $state(1);
  let pwSymbols = $state(true);
  let pwNumbers = $state(true);
  let pwUppercase = $state(true);
  let pwRes = $state<PasswordResult | null>(null);

  // Text
  let textInput = $state('RestApiRust All In One API');
  let textOperation = $state('analyze');
  let textDedup = $state(false);
  let textRes = $state<TextResult | null>(null);

  // Time
  let timeInput = $state('now');
  let timeRes = $state<TimeResult | null>(null);

  const TOOLS: Record<ToolMode, { label: string; hint: string }> = {
    qr: {
      label: 'QR Code',
      hint: 'Buat QR Code SVG + ASCII dari teks atau URL (maks 1000 karakter).',
    },
    hash: {
      label: 'Hash & HMAC',
      hint: 'Hitung SHA-256, SHA-384, SHA-512, atau HMAC-SHA256 dalam hex & base64.',
    },
    encode: {
      label: 'Encode / Decode',
      hint: 'Base64, Base64URL, Hex, URL encode/decode, dan inspeksi payload JWT.',
    },
    password: {
      label: 'Generator',
      hint: 'Buat password aman, UUID v4, token hex, atau passphrase beserta entropi.',
    },
    text: {
      label: 'Teks',
      hint: 'Statistik teks, slug URL, konversi huruf, dan pembersihan baris.',
    },
    time: {
      label: 'Waktu',
      hint: 'Konversi Unix timestamp, RFC3339, atau YYYY-MM-DD ke UTC/WIB/WITA/WIT.',
    },
  };

  const ENCODE_MODES = [
    'base64-encode',
    'base64-decode',
    'base64url-encode',
    'base64url-decode',
    'hex-encode',
    'hex-decode',
    'url-encode',
    'url-decode',
    'jwt-decode',
  ];

  function switchMode(next: ToolMode) {
    mode = next;
    error = '';
    copyNote = '';
    lastResponse = null;
    qrRes = null;
    hashRes = null;
    encodeRes = null;
    pwRes = null;
    textRes = null;
    timeRes = null;
  }

  function clearResults() {
    error = '';
    copyNote = '';
    if (mode === 'qr') qrRes = null;
    else if (mode === 'hash') hashRes = null;
    else if (mode === 'encode') encodeRes = null;
    else if (mode === 'password') pwRes = null;
    else if (mode === 'text') textRes = null;
    else timeRes = null;
  }

  async function run(event?: SubmitEvent) {
    event?.preventDefault();
    clearResults();

    let endpoint = '';
    let method = 'GET';
    let body: string | undefined;

    if (mode === 'qr') {
      const text = qrText.trim();
      if (!text) {
        error = 'Masukkan teks atau URL untuk QR Code.';
        return;
      }
      const params = new URLSearchParams();
      params.set('text', text);
      params.set('size', String(qrSize));
      endpoint = `/api/tools/qr?${params.toString()}`;
    } else if (mode === 'hash') {
      const text = hashText;
      if (!text) {
        error = 'Masukkan teks yang ingin di-hash.';
        return;
      }
      const payload: Record<string, string> = { text, algorithm: hashAlgorithm };
      if (hashAlgorithm === 'hmac-sha256') {
        if (!hashSecret) {
          error = 'Kunci rahasia wajib diisi untuk HMAC-SHA256.';
          return;
        }
        payload.secret = hashSecret;
      }
      endpoint = '/api/tools/hash';
      method = 'POST';
      body = JSON.stringify(payload);
    } else if (mode === 'encode') {
      if (!encodeInput) {
        error = 'Masukkan input yang akan diproses.';
        return;
      }
      endpoint = '/api/tools/encode';
      method = 'POST';
      body = JSON.stringify({ input: encodeInput, mode: encodeMode });
    } else if (mode === 'password') {
      const params = new URLSearchParams();
      params.set('format', pwFormat);
      params.set('length', String(pwLength));
      params.set('count', String(pwCount));
      params.set('symbols', String(pwSymbols));
      params.set('numbers', String(pwNumbers));
      params.set('uppercase', String(pwUppercase));
      endpoint = `/api/tools/password?${params.toString()}`;
    } else if (mode === 'text') {
      if (!textInput.trim()) {
        error = 'Masukkan teks yang ingin dianalisis.';
        return;
      }
      endpoint = '/api/tools/text';
      method = 'POST';
      body = JSON.stringify({
        text: textInput,
        operation: textOperation,
        deduplicate_lines: textDedup,
      });
    } else {
      const params = new URLSearchParams();
      const value = timeInput.trim();
      if (value) params.set('input', value);
      endpoint = `/api/tools/time?${params.toString()}`;
    }

    loading = true;
    lastUrl = endpoint;
    lastMethod = method;
    lastRequestBody = body;

    try {
      const res = await apiFetch(
        endpoint,
        body
          ? {
              method,
              headers: { 'content-type': 'application/json' },
              body,
              timeoutMs: 12_000,
            }
          : { method, timeoutMs: 12_000 },
      );
      lastResponse = res;
      if (!isSuccessStatus(res.status)) {
        error = errorMessage(res);
        return;
      }
      const json = parseJson(res.bodyText) as Envelope<unknown> | null;
      const data = json?.data;
      if (mode === 'qr') qrRes = data as QrJsonResult;
      else if (mode === 'hash') hashRes = data as HashResult;
      else if (mode === 'encode') encodeRes = data as EncodeResult;
      else if (mode === 'password') pwRes = data as PasswordResult;
      else if (mode === 'text') textRes = data as TextResult;
      else timeRes = data as TimeResult;
    } catch (err) {
      error = err instanceof NetworkError ? err.message : 'Permintaan tool gagal.';
    } finally {
      loading = false;
    }
  }

  async function copyValue(value: string, label = 'Teks tersalin.') {
    copyNote = (await copyText(value)) ? label : 'Gagal menyalin.';
  }

  function applyQr(text: string) {
    qrText = text;
    void run();
  }

  function applyEncode(input: string, nextMode: string) {
    encodeInput = input;
    encodeMode = nextMode;
    void run();
  }

  function applyTime(value: string) {
    timeInput = value;
    void run();
  }

  let encodedOutput = $derived.by(() => {
    if (!encodeRes) return '';
    if (typeof encodeRes.output === 'string') return encodeRes.output;
    return JSON.stringify(encodeRes.output, null, 2);
  });

  let hashDigestRows = $derived(
    hashRes ? Object.entries(hashRes.digests) : [],
  );
</script>

<div class="studio-card">
  <div class="studio-head">
    <div>
      <h3>Developer Tools</h3>
      <p class="hint">
        Utilitas pengembang serba guna yang berjalan langsung di server Rust: QR, hash, encoding,
        generator rahasia, analisis teks, dan konverter waktu.
      </p>
    </div>
  </div>

  <div class="pill-tabs" role="tablist" aria-label="Pilih tool">
    {#each Object.entries(TOOLS) as [id, meta] (id)}
      <button
        type="button"
        role="tab"
        aria-selected={mode === id}
        class="pill-tab"
        class:active={mode === id}
        onclick={() => switchMode(id as ToolMode)}
      >
        {meta.label}
      </button>
    {/each}
  </div>

  <p class="hint">{TOOLS[mode].hint}</p>

  <form class="tools-form" onsubmit={run}>
    {#if mode === 'qr'}
      <div class="field main-field">
        <label for="qr-text">Teks / URL</label>
        <input
          id="qr-text"
          class="input"
          type="text"
          bind:value={qrText}
          placeholder="https://contoh.com"
          maxlength="1000"
          autocomplete="off"
        />
      </div>
      <div class="field num-field">
        <label for="qr-size">Ukuran (px)</label>
        <input id="qr-size" class="input" type="number" min="128" max="1024" bind:value={qrSize} />
      </div>
    {:else if mode === 'hash'}
      <div class="field main-field">
        <label for="hash-text">Teks Masukan</label>
        <input
          id="hash-text"
          class="input"
          type="text"
          bind:value={hashText}
          placeholder="Teks untuk di-hash"
          autocomplete="off"
        />
      </div>
      <div class="field opt-field">
        <label for="hash-alg">Algoritma</label>
        <select id="hash-alg" class="input" bind:value={hashAlgorithm}>
          <option value="all">Semua</option>
          <option value="sha256">SHA-256</option>
          <option value="sha384">SHA-384</option>
          <option value="sha512">SHA-512</option>
          <option value="hmac-sha256">HMAC-SHA256</option>
        </select>
      </div>
      {#if hashAlgorithm === 'hmac-sha256'}
        <div class="field opt-field">
          <label for="hash-secret">Kunci Rahasia</label>
          <input
            id="hash-secret"
            class="input"
            type="text"
            bind:value={hashSecret}
            placeholder="secret"
            autocomplete="off"
          />
        </div>
      {/if}
    {:else if mode === 'encode'}
      <div class="field main-field">
        <label for="encode-input">Input</label>
        <textarea
          id="encode-input"
          class="input"
          rows="3"
          bind:value={encodeInput}
          placeholder="String atau token"
        ></textarea>
      </div>
      <div class="field opt-field">
        <label for="encode-mode">Mode</label>
        <select id="encode-mode" class="input" bind:value={encodeMode}>
          {#each ENCODE_MODES as item (item)}
            <option value={item}>{item}</option>
          {/each}
        </select>
      </div>
    {:else if mode === 'password'}
      <div class="field opt-field">
        <label for="pw-format">Format</label>
        <select id="pw-format" class="input" bind:value={pwFormat}>
          <option value="password">Password</option>
          <option value="uuid">UUID v4</option>
          <option value="hex">Hex Token</option>
          <option value="passphrase">Passphrase</option>
        </select>
      </div>
      <div class="field num-field">
        <label for="pw-length">Panjang</label>
        <input id="pw-length" class="input" type="number" min="6" max="128" bind:value={pwLength} />
      </div>
      <div class="field num-field">
        <label for="pw-count">Jumlah</label>
        <input id="pw-count" class="input" type="number" min="1" max="20" bind:value={pwCount} />
      </div>
      {#if pwFormat === 'password'}
        <label class="check-field">
          <input type="checkbox" bind:checked={pwSymbols} />
          <span>Simbol</span>
        </label>
        <label class="check-field">
          <input type="checkbox" bind:checked={pwNumbers} />
          <span>Angka</span>
        </label>
        <label class="check-field">
          <input type="checkbox" bind:checked={pwUppercase} />
          <span>Kapital</span>
        </label>
      {/if}
    {:else if mode === 'text'}
      <div class="field full-field">
        <label for="text-input">Teks</label>
        <textarea
          id="text-input"
          class="input"
          rows="4"
          bind:value={textInput}
          placeholder="Tempel teks di sini"
        ></textarea>
      </div>
      <div class="field opt-field">
        <label for="text-op">Operasi</label>
        <select id="text-op" class="input" bind:value={textOperation}>
          <option value="analyze">Analisis</option>
          <option value="slug">Slug URL</option>
          <option value="cases">Konversi Huruf</option>
          <option value="clean">Rapikan Baris</option>
        </select>
      </div>
      <label class="check-field">
        <input type="checkbox" bind:checked={textDedup} />
        <span>Hapus baris duplikat</span>
      </label>
    {:else}
      <div class="field main-field">
        <label for="time-input">Input Waktu</label>
        <input
          id="time-input"
          class="input"
          type="text"
          bind:value={timeInput}
          placeholder="now / 1700000000 / 2026-01-01 / RFC3339"
          autocomplete="off"
        />
      </div>
    {/if}

    <div class="submit-field">
      <button type="submit" class="btn btn-primary" disabled={loading}>
        {loading
          ? 'Memproses...'
          : mode === 'qr'
            ? 'Buat QR'
            : mode === 'hash'
              ? 'Hitung Hash'
              : mode === 'encode'
                ? 'Proses'
                : mode === 'password'
                  ? 'Generate'
                  : mode === 'text'
                    ? 'Olah Teks'
                    : 'Konversi'}
      </button>
    </div>
  </form>

  {#if mode === 'qr'}
    <div class="quick-chips">
      <span class="hint">Contoh:</span>
      <button type="button" class="quick-chip" onclick={() => applyQr('https://rust-lang.org')}>
        rust-lang.org
      </button>
      <button type="button" class="quick-chip" onclick={() => applyQr('https://github.com')}>
        github.com
      </button>
    </div>
  {:else if mode === 'encode'}
    <div class="quick-chips">
      <span class="hint">Contoh:</span>
      <button
        type="button"
        class="quick-chip"
        onclick={() => applyEncode('RestApiRust', 'base64-encode')}
      >
        Base64 encode
      </button>
      <button
        type="button"
        class="quick-chip"
        onclick={() => applyEncode('UmVzdEFwaVJ1c3Q=', 'base64-decode')}
      >
        Base64 decode
      </button>
      <button
        type="button"
        class="quick-chip"
        onclick={() =>
          applyEncode(
            [
              'eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9',
              'eyJzdWIiOiIxMjMiLCJuYW1lIjoiUmVzdEFwaVJ1c3QifQ',
              'c2ln',
            ].join('.'),
            'jwt-decode',
          )}
      >
        JWT decode
      </button>
    </div>
  {:else if mode === 'time'}
    <div class="quick-chips">
      <span class="hint">Contoh:</span>
      <button type="button" class="quick-chip" onclick={() => applyTime('now')}>sekarang</button>
      <button type="button" class="quick-chip" onclick={() => applyTime('1700000000')}>
        unix 1700000000
      </button>
      <button type="button" class="quick-chip" onclick={() => applyTime('2026-01-01')}>
        2026-01-01
      </button>
    </div>
  {/if}

  {#if copyNote}
    <p class="notice notice-ok" aria-live="polite">{copyNote}</p>
  {/if}

  {#if error}
    <div class="notice notice-error" role="alert">{error}</div>
  {/if}

  {#if qrRes}
    <div class="qr-result subcard">
      <img class="qr-img" src={qrRes.svg_data_uri} alt={`QR Code untuk ${qrRes.text}`} />
      <div class="qr-meta">
        <div class="badges-row">
          <span class="cat-badge cat-tools">QR Code</span>
          <span class="tag">{qrRes.modules} modul</span>
          <span class="tag">{qrRes.size}px</span>
        </div>
        <p class="hint mono">{qrRes.text}</p>
        <div class="action-row">
          <button type="button" class="btn btn-small" onclick={() => copyValue(qrRes?.svg ?? '', 'SVG tersalin.')}>
            Salin SVG
          </button>
          <a class="btn btn-small" href={qrRes.svg_data_uri} download="qrcode.svg">
            Unduh SVG
          </a>
        </div>
        <pre class="code-block qr-ascii">{qrRes.ascii}</pre>
      </div>
    </div>
  {/if}

  {#if hashRes}
    <div class="subcard result-stack">
      <div class="badges-row">
        <span class="cat-badge cat-tools">Hash</span>
        <span class="tag">{hashRes.algorithm}</span>
        <span class="tag">{hashRes.byte_length} byte</span>
      </div>
      {#each hashDigestRows as [algo, digest] (algo)}
        <div class="digest-row">
          <div class="digest-head">
            <strong>{algo}</strong>
            <button
              type="button"
              class="btn btn-small"
              onclick={() => copyValue(digest.hex, `Hex ${algo} tersalin.`)}
            >
              Salin Hex
            </button>
          </div>
          <code class="digest-value">hex: {digest.hex}</code>
          <code class="digest-value">b64: {digest.base64}</code>
        </div>
      {/each}
    </div>
  {/if}

  {#if encodeRes}
    <div class="subcard result-stack">
      <div class="badges-row">
        <span class="cat-badge cat-tools">{encodeRes.mode}</span>
        <span class="tag">{encodeRes.input_length} karakter input</span>
      </div>
      <pre class="code-block">{encodedOutput}</pre>
      <div class="action-row">
        <button type="button" class="btn btn-small" onclick={() => copyValue(encodedOutput, 'Hasil tersalin.')}>
          Salin Hasil
        </button>
      </div>
    </div>
  {/if}

  {#if pwRes}
    <div class="subcard result-stack">
      <div class="badges-row">
        <span class="cat-badge cat-tools">{pwRes.format}</span>
        <span class="tag">{pwRes.count} item</span>
        <span class="tag">Entropi ± {pwRes.entropy_bits.toFixed(1)} bit</span>
      </div>
      <ul class="pw-list">
        {#each pwRes.items as item, idx (`${item}:${idx}`)}
          <li>
            <code class="pw-value">{item}</code>
            <button
              type="button"
              class="btn btn-small"
              onclick={() => copyValue(item, 'Item tersalin.')}
            >
              Salin
            </button>
          </li>
        {/each}
      </ul>
      <div class="action-row">
        <button
          type="button"
          class="btn btn-small"
          onclick={() => copyValue(pwRes?.items.join('\n') ?? '', 'Semua item tersalin.')}
        >
          Salin Semua
        </button>
      </div>
    </div>
  {/if}

  {#if textRes}
    <div class="subcard result-stack">
      <div class="badges-row">
        <span class="cat-badge cat-tools">{textRes.operation}</span>
        <span class="tag">{formatNumber(textRes.stats.words)} kata</span>
        <span class="tag">{formatNumber(textRes.stats.chars)} karakter</span>
        <span class="tag">{formatSeconds(textRes.stats.reading_time_seconds)} baca</span>
      </div>
      <dl class="stats-grid">
        <div><dt>Karakter</dt><dd>{formatNumber(textRes.stats.chars)}</dd></div>
        <div><dt>Tanpa spasi</dt><dd>{formatNumber(textRes.stats.chars_no_spaces)}</dd></div>
        <div><dt>Byte</dt><dd>{formatNumber(textRes.stats.bytes)}</dd></div>
        <div><dt>Kata</dt><dd>{formatNumber(textRes.stats.words)}</dd></div>
        <div><dt>Baris</dt><dd>{formatNumber(textRes.stats.lines)}</dd></div>
        <div><dt>Kalimat</dt><dd>{formatNumber(textRes.stats.sentences)}</dd></div>
      </dl>
      <div class="digest-row">
        <div class="digest-head">
          <strong>Slug</strong>
          <button type="button" class="btn btn-small" onclick={() => copyValue(textRes?.slug ?? '', 'Slug tersalin.')}>
            Salin Slug
          </button>
        </div>
        <code class="digest-value">{textRes.slug}</code>
      </div>
      <div class="cases-grid">
        {#each Object.entries(textRes.cases) as [name, value] (name)}
          <div class="case-row">
            <span class="tag">{name}</span>
            <code class="case-value">{value}</code>
          </div>
        {/each}
      </div>
      <pre class="code-block">{textRes.cleaned}</pre>
    </div>
  {/if}

  {#if timeRes}
    <dl class="stats-grid time-grid">
      <div><dt>Input</dt><dd class="mono">{timeRes.input}</dd></div>
      <div><dt>Unix (detik)</dt><dd class="mono">{timeRes.unix_seconds}</dd></div>
      <div><dt>Unix (milidetik)</dt><dd class="mono">{String(timeRes.unix_millis)}</dd></div>
      <div><dt>Hari</dt><dd>{timeRes.weekday}</dd></div>
      <div><dt>UTC</dt><dd class="mono">{timeRes.iso_utc}</dd></div>
      <div><dt>WIB (UTC+7)</dt><dd class="mono">{timeRes.wib}</dd></div>
      <div><dt>WITA (UTC+8)</dt><dd class="mono">{timeRes.wita}</dd></div>
      <div><dt>WIT (UTC+9)</dt><dd class="mono">{timeRes.wit}</dd></div>
      <div><dt>Kabisat</dt><dd>{timeRes.is_leap_year ? 'Ya' : 'Tidak'}</dd></div>
    </dl>
  {/if}

  {#if lastResponse}
    <ApiInspector
      method={lastMethod}
      url={lastUrl}
      requestBody={lastRequestBody}
      response={lastResponse}
    />
  {/if}
</div>

<style>
  .studio-card {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .studio-head h3 {
    font-size: 1.2rem;
  }

  .tools-form {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: end;
  }

  .main-field {
    flex: 1 1 280px;
  }

  .opt-field {
    flex: 0 1 180px;
  }

  .num-field {
    flex: 0 1 110px;
  }

  .full-field {
    flex: 1 1 100%;
  }

  .submit-field {
    flex: none;
  }

  .check-field {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-height: 40px;
    font-weight: 600;
    font-size: 0.9rem;
  }

  .badges-row,
  .action-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }

  .result-stack {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .qr-result {
    display: flex;
    flex-wrap: wrap;
    gap: 18px;
    align-items: flex-start;
  }

  .qr-img {
    width: 180px;
    height: 180px;
    max-width: 100%;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: #ffffff;
    padding: 8px;
    flex: none;
  }

  .qr-meta {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
    flex: 1 1 260px;
  }

  .qr-ascii {
    max-height: 220px;
    font-size: 0.62rem;
    line-height: 1;
    white-space: pre;
  }

  .digest-row {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .digest-head {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    justify-content: space-between;
  }

  .digest-value,
  .case-value {
    display: block;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--code-bg);
    font-size: 0.82rem;
    overflow-wrap: anywhere;
  }

  .pw-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .pw-list li {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    justify-content: space-between;
  }

  .pw-value {
    font-size: 0.92rem;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .stats-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(180px, 100%), 1fr));
    gap: 10px;
    margin: 0;
  }

  .stats-grid > div {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    min-width: 0;
  }

  .stats-grid dt {
    color: var(--muted);
    font-size: 0.78rem;
    font-weight: 600;
  }

  .stats-grid dd {
    margin: 0;
    font-weight: 700;
    overflow-wrap: anywhere;
  }

  .cases-grid {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .case-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }

  .case-value {
    flex: 1 1 240px;
  }
</style>
