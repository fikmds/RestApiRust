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
  let fieldErrors = $state<Record<string, string>>({});
  let copyNote = $state('');
  let lastUrl = $state('');
  let lastMethod = $state('GET');
  let lastRequestBody = $state<string | undefined>(undefined);
  let lastResponse = $state<ApiResponse | null>(null);
  let controller: AbortController | null = null;
  let requestSeq = 0;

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

  let hasResult = $derived(
    Boolean(qrRes || hashRes || encodeRes || pwRes || textRes || timeRes),
  );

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

  function clearFieldError(key: string) {
    if (!fieldErrors[key]) return;
    const next = { ...fieldErrors };
    delete next[key];
    fieldErrors = next;
  }

  function focusField(id: string) {
    const el = document.getElementById(id);
    if (el instanceof HTMLElement) {
      el.focus();
      if (el instanceof HTMLInputElement) el.select();
    }
  }

  function cancel() {
    controller?.abort();
  }

  function hideImage(event: Event) {
    const img = event.currentTarget as HTMLImageElement | null;
    if (img) img.hidden = true;
  }
  function showImage(event: Event) {
    (event.currentTarget as HTMLImageElement).hidden = false;
  }

  function switchMode(next: ToolMode) {
    if (loading) return;
    requestSeq += 1;
    controller?.abort();
    controller = null;
    mode = next;
    error = '';
    fieldErrors = {};
    copyNote = '';
    lastResponse = null;
    qrRes = null;
    hashRes = null;
    encodeRes = null;
    pwRes = null;
    textRes = null;
    timeRes = null;
  }

  async function run(event?: SubmitEvent) {
    event?.preventDefault();
    error = '';
    const errors: Record<string, string> = {};

    if (mode === 'qr') {
      if (!qrText.trim()) {
        errors.qr = 'Masukkan teks atau URL untuk QR Code.';
      }
      const size = Number(qrSize);
      if (!Number.isInteger(size) || size < 128 || size > 1024) {
        errors.qrSize = 'Ukuran harus bilangan bulat 128 sampai 1024.';
      }
    } else if (mode === 'hash') {
      if (!hashText) {
        errors.hashText = 'Masukkan teks yang ingin di-hash.';
      }
      if (hashAlgorithm === 'hmac-sha256' && !hashSecret) {
        errors.hmac = "Kunci rahasia wajib diisi untuk HMAC-SHA256.";
      }
    } else if (mode === 'encode') {
      if (!encodeInput) {
        errors.encodeInput = 'Masukkan input yang akan diproses.';
      }
    } else if (mode === 'password') {
      const length = Number(pwLength);
      const count = Number(pwCount);
      if (!Number.isInteger(length) || length < 6 || length > 128) {
        errors.pwLength = 'Panjang harus bilangan bulat 6 sampai 128.';
      }
      if (!Number.isInteger(count) || count < 1 || count > 20) {
        errors.pwCount = 'Jumlah harus bilangan bulat 1 sampai 20.';
      }
    } else if (mode === 'text') {
      if (!textInput.trim()) {
        errors.textInput = 'Masukkan teks yang ingin dianalisis.';
      }
    }

    fieldErrors = errors;
    if (Object.keys(errors).length > 0) {
      const ids: Record<string, string> = {
        qr: 'qr-text',
        qrSize: 'qr-size',
        hashText: 'hash-text',
        hmac: "hash-secret",
        encodeInput: 'encode-input',
        pwLength: 'pw-length',
        pwCount: 'pw-count',
        textInput: 'text-input',
      };
      const first = Object.keys(errors)[0];
      if (first && ids[first]) focusField(ids[first]);
      return;
    }

    const requestMode = mode;
    const seq = ++requestSeq;
    controller?.abort();
    const current = new AbortController();
    controller = current;
    error = '';
    copyNote = '';

    let endpoint = '';
    let method = 'GET';
    let body: string | undefined;

    if (mode === 'qr') {
      const text = qrText.trim();
      const params = new URLSearchParams();
      params.set('text', text);
      params.set('size', String(qrSize));
      endpoint = `/api/tools/qr?${params.toString()}`;
    } else if (mode === 'hash') {
      const text = hashText;
      const payload: Record<string, string> = { text, algorithm: hashAlgorithm };
      if (hashAlgorithm === 'hmac-sha256') {
        if (!hashSecret) {
          return;
        }
        payload.secret = hashSecret;
      }
      endpoint = '/api/tools/hash';
      method = 'POST';
      body = JSON.stringify(payload);
    } else if (mode === 'encode') {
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
              signal: current.signal,
            }
          : { method, timeoutMs: 12_000, signal: current.signal },
      );
      if (seq !== requestSeq) return;
      lastResponse = res;
      if (!isSuccessStatus(res.status)) {
        error = errorMessage(res);
        return;
      }
      const json = parseJson(res.bodyText) as Envelope<unknown> | null;
      const data = json?.data;
      if (requestMode === 'qr') qrRes = data as QrJsonResult;
      else if (requestMode === 'hash') hashRes = data as HashResult;
      else if (requestMode === 'encode') encodeRes = data as EncodeResult;
      else if (requestMode === 'password') pwRes = data as PasswordResult;
      else if (requestMode === 'text') textRes = data as TextResult;
      else timeRes = data as TimeResult;
    } catch (err) {
      if (seq !== requestSeq) return;
      if (err instanceof NetworkError && err.kind === 'canceled') return;
      error = err instanceof NetworkError ? err.message : 'Permintaan tool gagal.';
    } finally {
      if (seq === requestSeq) {
        loading = false;
        controller = null;
      }
    }
  }

  async function copyValue(value: string, label = 'Teks tersalin.') {
    copyNote = (await copyText(value)) ? label : 'Gagal menyalin.';
  }

  function applyQr(text: string) {
    if (loading) return;
    qrText = text;
    void run();
  }

  function applyEncode(input: string, nextMode: string) {
    if (loading) return;
    encodeInput = input;
    encodeMode = nextMode;
    void run();
  }

  function applyTime(value: string) {
    if (loading) return;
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

<div class="studio-card" aria-busy={loading} aria-labelledby="tools-title">
  <div class="studio-head">
    <div>
      <h2 id="tools-title">Alat bantu pengembang</h2>
      <p class="hint">
        Utilitas pengembang yang berjalan di server: QR, hash, encoding, generator rahasia,
        analisis teks, dan konverter waktu.
      </p>
    </div>
  </div>

  <div class="pill-tabs" role="group" aria-label="Pilih tool">
    {#each Object.entries(TOOLS) as [id, meta] (id)}
      <button
        type="button"
        aria-pressed={mode === id}
        class="pill-tab"
        class:active={mode === id}
        disabled={loading}
        onclick={() => switchMode(id as ToolMode)}
      >
        {meta.label}
      </button>
    {/each}
  </div>

  <p class="hint">{TOOLS[mode].hint}</p>

  <form class="tools-form" novalidate onsubmit={run}>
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
          enterkeyhint="go"
          aria-invalid={fieldErrors.qr ? 'true' : undefined}
          aria-describedby={fieldErrors.qr ? 'qr-text-error' : undefined}
          oninput={() => clearFieldError('qr')}
        />
        {#if fieldErrors.qr}
          <p class="error-text" id="qr-text-error">{fieldErrors.qr}</p>
        {/if}
      </div>
      <div class="field num-field">
        <label for="qr-size">Ukuran (px)</label>
        <input
          id="qr-size"
          class="input"
          type="number"
          min="128"
          max="1024"
          bind:value={qrSize}
          enterkeyhint="done"
          aria-invalid={fieldErrors.qrSize ? 'true' : undefined}
          aria-describedby={fieldErrors.qrSize ? 'qr-size-error' : undefined}
          oninput={() => clearFieldError('qrSize')}
        />
        {#if fieldErrors.qrSize}
          <p class="error-text" id="qr-size-error">{fieldErrors.qrSize}</p>
        {/if}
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
          enterkeyhint="done"
          aria-invalid={fieldErrors.hashText ? 'true' : undefined}
          aria-describedby={fieldErrors.hashText ? 'hash-text-error' : undefined}
          oninput={() => clearFieldError('hashText')}
        />
        {#if fieldErrors.hashText}
          <p class="error-text" id="hash-text-error">{fieldErrors.hashText}</p>
        {/if}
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
            enterkeyhint="done"
            aria-invalid={fieldErrors.hmac ? 'true' : undefined}
            aria-describedby={fieldErrors.hmac ? 'hash-secret-error' : undefined}
            oninput={() => clearFieldError('hmac')}
          />
          {#if fieldErrors.hmac}
            <p class="error-text" id="hash-secret-error">{fieldErrors.hmac}</p>
          {/if}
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
          aria-invalid={fieldErrors.encodeInput ? 'true' : undefined}
          aria-describedby={fieldErrors.encodeInput ? 'encode-input-error' : undefined}
          oninput={() => clearFieldError('encodeInput')}
        ></textarea>
        {#if fieldErrors.encodeInput}
          <p class="error-text" id="encode-input-error">{fieldErrors.encodeInput}</p>
        {/if}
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
        <input
          id="pw-length"
          class="input"
          type="number"
          min="6"
          max="128"
          bind:value={pwLength}
          enterkeyhint="next"
          aria-invalid={fieldErrors.pwLength ? 'true' : undefined}
          aria-describedby={fieldErrors.pwLength ? 'pw-length-error' : undefined}
          oninput={() => clearFieldError('pwLength')}
        />
        {#if fieldErrors.pwLength}
          <p class="error-text" id="pw-length-error">{fieldErrors.pwLength}</p>
        {/if}
      </div>
      <div class="field num-field">
        <label for="pw-count">Jumlah</label>
        <input
          id="pw-count"
          class="input"
          type="number"
          min="1"
          max="20"
          bind:value={pwCount}
          enterkeyhint="done"
          aria-invalid={fieldErrors.pwCount ? 'true' : undefined}
          aria-describedby={fieldErrors.pwCount ? 'pw-count-error' : undefined}
          oninput={() => clearFieldError('pwCount')}
        />
        {#if fieldErrors.pwCount}
          <p class="error-text" id="pw-count-error">{fieldErrors.pwCount}</p>
        {/if}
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
          aria-invalid={fieldErrors.textInput ? 'true' : undefined}
          aria-describedby={fieldErrors.textInput ? 'text-input-error' : undefined}
          oninput={() => clearFieldError('textInput')}
        ></textarea>
        {#if fieldErrors.textInput}
          <p class="error-text" id="text-input-error">{fieldErrors.textInput}</p>
        {/if}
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
          enterkeyhint="done"
        />
      </div>
    {/if}

    <div class="submit-field form-actions">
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
                  ? 'Buat'
                  : mode === 'text'
                    ? 'Olah Teks'
                    : 'Konversi'}
      </button>
      {#if loading}
        <button type="button" class="btn btn-small" onclick={cancel}>Batal</button>
        {#if hasResult}
          <span class="updating" role="status">Memperbarui…</span>
        {/if}
      {/if}
    </div>
  </form>

  {#if mode === 'qr'}
    <div class="quick-chips">
      <span class="hint">Contoh:</span>
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
        onclick={() => applyQr('https://rust-lang.org')}
      >
        rust-lang.org
      </button>
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
        onclick={() => applyQr('https://github.com')}
      >
        github.com
      </button>
    </div>
  {:else if mode === 'encode'}
    <div class="quick-chips">
      <span class="hint">Contoh:</span>
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
        onclick={() => applyEncode('RestApiRust', 'base64-encode')}
      >
        Base64 encode
      </button>
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
        onclick={() => applyEncode('UmVzdEFwaVJ1c3Q=', 'base64-decode')}
      >
        Base64 decode
      </button>
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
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
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
        onclick={() => applyTime('now')}
      >
        sekarang
      </button>
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
        onclick={() => applyTime('1700000000')}
      >
        unix 1700000000
      </button>
      <button
        type="button"
        class="quick-chip"
        disabled={loading}
        onclick={() => applyTime('2026-01-01')}
      >
        2026-01-01
      </button>
    </div>
  {/if}

  {#if copyNote}
    <p class="notice notice-ok" aria-live="polite">{copyNote}</p>
  {/if}

  {#if error}
    <div class="notice notice-error" role="alert">
      <p>{error}</p>
      <button type="button" class="btn btn-small retry" onclick={() => void run()}>
        Coba lagi
      </button>
    </div>
  {/if}

  {#if qrRes}
    <div class="qr-result subcard">
      <img
        class="qr-img"
        src={qrRes.svg_data_uri}
        alt={`QR Code untuk ${qrRes.text}`}
        referrerpolicy="no-referrer"
        onerror={hideImage} onload={showImage}
      />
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
    aspect-ratio: 1 / 1;
    max-width: 100%;
    object-fit: contain;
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
