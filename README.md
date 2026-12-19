# Rust Axum REST API

REST API **All-in-One** pakai **Rust + Axum** dengan arsitektur
**plugin-based**: tiap kelompok endpoint hidup sebagai plugin yang
mendaftarkan route sekaligus metadata-nya ke satu registry. Plugin yang
aktif: `system`, `items`, `downloader`, `search`, `facts`, dan `tools`
(total 33 endpoint). Di atasnya ada **dashboard frontend Svelte 5 + Vite**
berbentuk studio all-in-one yang disajikan server yang sama dari root `/`.

Data item disimpan **in-memory** saja. Artinya data hilang setiap server
restart. Proyek ini **belum ada database dan belum ada auth**; fokusnya di
fondasi API, pola plugin, dashboard, dan batas pengaman (rate limit,
limit konkurensi, limit ukuran) yang bisa diatur lewat environment.

> ⚠️ **Belum ada auth, dan UI-nya publik.** Siapa pun yang bisa menjangkau
> server ini bisa membuka dashboard, membaca, dan mengubah item lewat CRUD.
> Jangan ekspos ke publik untuk data beneran sebelum auth ditambahkan;
> untuk demo publik, anggap semua item bisa ditulis siapa saja yang tahu
> URL-nya. Rate limit di bawah ini pengaman demo, bukan pengganti auth.

## Struktur folder

```text
rust-axum-rest-api/
├── .gitignore
├── Cargo.toml
├── Cargo.lock
├── README.md
├── RESEARCH.md            # catatan riset versi, framework, dan frontend
├── frontend/              # dashboard Svelte 5 + Vite
│   ├── index.html
│   ├── package.json       # svelte ^5.61.0, vite ^8.4.2, node >=20.19.0
│   ├── package-lock.json
│   ├── svelte.config.js
│   ├── tsconfig.json
│   ├── tsconfig.node.json
│   ├── vite.config.ts     # dev/preview proxy /api -> 127.0.0.1:3000
│   ├── public/
│   │   ├── theme-init.js  # inisialisasi tema sebelum render
│   │   └── favicon.svg
│   └── src/
│       ├── main.ts
│       ├── App.svelte     # shell studio + tab Downloader/Search/Fakta/Tools/Items/Explorer
│       ├── app.css
│       ├── vite-env.d.ts
│       └── lib/
│           ├── api.ts, format.ts, types.ts
│           └── components/  # DownloaderStudio, SearchStudio, FactsStudio,
│                            # ToolsStudio, ItemsPanel, EndpointExplorer,
│                            # HealthStrip, ApiInspector, MethodChip, TryIt
│   # hasil build: frontend/dist/ (tidak di-commit)
├── src/
│   ├── main.rs            # entry point tipis
│   ├── lib.rs             # build_app()/build_app_with_config(): perakitan + daftar plugin
│   ├── modules/           # core bersama (bukan endpoint)
│   │   ├── mod.rs
│   │   ├── config.rs      # baca + validasi environment
│   │   ├── error.rs       # ApiError + error envelope
│   │   ├── extractors.rs  # extractor JSON/query/path -> error envelope
│   │   ├── frontend.rs    # sajikan file statis dashboard di root + fallback SPA
│   │   ├── limit.rs       # rate limit + limit konkurensi per IP/global
│   │   ├── loader.rs      # loader plugin (route + metadata bersamaan)
│   │   ├── middleware.rs  # x-request-id, CORS, security/cache headers, query guard, head strip
│   │   ├── registry.rs    # registry metadata + validasinya
│   │   ├── response.rs    # success envelope + pagination
│   │   ├── state.rs       # AppState bersama
│   │   ├── upstream.rs    # HTTP client eksternal + proteksi SSRF & DNS pinning
│   │   └── validation.rs  # validasi field -> errors[{field,code,message}]
│   └── plugins/
│       ├── mod.rs         # deklarasi kategori plugin
│       ├── params.rs      # typed params: HttpMethod, ParamDef, EndpointMeta
│       ├── system/        # plugin system (4 endpoint)
│       ├── items/         # plugin items (9 endpoint) + store in-memory
│       ├── downloader/    # plugin downloader (4 endpoint): TikTok, YouTube, extract, probe
│       ├── search/        # plugin search (6 endpoint): Wikipedia, GitHub, crates, musik, buku, kamus
│       ├── facts/         # plugin facts (4 endpoint): search, random, onthisday, quotes
│       └── tools/         # plugin tools (6 endpoint): qr, hash, encode, password, text, time
└── tests/
    ├── api.rs             # integration test semua method + katalog
    ├── all_in_one.rs      # integration test offline/mock untuk plugin baru & SSRF
    ├── frontend.rs        # fallback frontend/API 404
    ├── limits.rs          # rate limit, konkurensi, timeout, body limit
    ├── registry.rs        # test kontrak registry/loader
    └── common/mod.rs      # helper bersama integration test
```

Peran masing-masing:

| Bagian | Peran |
| --- | --- |
| `src/main.rs` | Entry point. Membaca konfigurasi dari environment, membangun aplikasi dari `lib.rs`, lalu menjalankan server. Logika bisnis tidak ditaruh di sini. |
| `src/lib.rs` | Merakit aplikasi: state bersama, daftar plugin aktif, router Axum dari registry, limit, dan penyajian frontend. Plugin baru didaftarkan di sini. |
| `src/modules/` | Modul pendukung lintas plugin: konfigurasi, format response, error, validasi, limit, middleware, frontend statis. Bukan tempat endpoint. |
| `src/modules/loader.rs` | Memuat plugin dan mendaftarkan route + metadata-nya ke registry. Duplikat method + path ditolak di sini saat startup. |
| `src/plugins/params.rs` | Definisi `ParamDef` dan `EndpointMeta`: deskripsi parameter dan metadata endpoint (termasuk `category`), supaya katalog lengkap dan konsisten. |
| `src/plugins/<kategori>/` | Satu folder per kategori plugin. `routes.rs` isinya panggilan `builder.route(meta, handler)` plus konstruktor metadata-nya; handler di `handlers.rs`, tipe di `types.rs`, logika/store di `service.rs` bila perlu. |
| `frontend/` | Dashboard Svelte 5 + Vite. Hasil `npm run build` masuk ke `frontend/dist/` dan disajikan backend dari root. |

## Kenapa Svelte 5 + Vite

Dashboard ini sekarang berupa studio all-in-one: downloader, multi-source
search, fakta, dev tools, CRUD item, katalog endpoint, dan status health.
Pilihannya jatuh ke Svelte 5 + Vite karena bundle-nya paling ringan dan
toolchain-nya sudah siap di mesin deploy (Node 22), tanpa perlu target
WebAssembly. Perbandingan buktinya (detail + sumber di
[RESEARCH.md](RESEARCH.md), addendum 2026-12-14):

| Pilihan | Ukuran bundle dashboard | Catatan |
| --- | --- | --- |
| **Svelte 5.61 + Vite 8.4.2 (dipilih)** | **36,2 kB gzip** hasil build lokal (rincian di bawah) | Node >= 20.19 (dekstop: Node 22); build cepat, output statis biasa. |
| React | 69,5 kB gzip untuk whole page | Pengukuran 6 Des 2026; runtime React ikut terkirim ke browser. |
| Leptos (CSR/WASM) | realistis 180-260 kB brotli | Perlu trunk + target wasm, yang belum ada di dekstop. |
| Dioxus (web/WASM) | 220-320 kB brotli | Sama, butuh toolchain wasm. |
| Yew (WASM) | 260-400 kB brotli | Paling berat untuk dashboard sekecil ini. |

Ukuran dashboard awal (2026-12-14) 36,2 kB gzip. Setelah redesign
all-in-one studio: JS **51,1 kB gzip**, CSS **6,4 kB gzip**, `index.html`
**0,5 kB gzip**, total sekitar **58 kB gzip** — masih jauh di bawah
kandidat WASM 180 kB+ brotli.

## Cara menjalankan

### 1. Prasyarat

- Rust (lewat [rustup](https://rustup.rs)), toolchain >= 1.85.
- Node.js >= 20.19 + npm (sesuai `engines` di `frontend/package.json`; deploy memakai Node 22), untuk build frontend.

### 2. Build frontend, lalu jalankan server

```bash
cd frontend
npm ci
npm run build
cd ..
cargo run
```

Secara default server jalan di `127.0.0.1:3000`:

- `http://127.0.0.1:3000/` membuka dashboard (frontend).
- `http://127.0.0.1:3000/api` info dasar API dalam JSON.
- `http://127.0.0.1:3000/api/health` health check.

> **Breaking change:** dulu `GET /` membalas info API dalam JSON. Sekarang
> root `/` adalah dashboard frontend, dan info API pindah ke `GET /api`.
> Client lama yang memanggil `GET /` untuk JSON harus pindah ke `/api`.

Folder hasil build frontend diatur lewat `STATIC_DIR`. Bila variabel itu
tidak diset/kosong, server mencari otomatis `frontend/dist` relatif
direktori kerja, lalu `frontend/dist` di setiap ancestor path executable;
kandidat otomatis hanya diterima bila `index.html` ada di dalamnya. Bila
`STATIC_DIR` diset tapi tidak ada `index.html` di dalamnya, atau pencarian
otomatis tidak menemukan apa pun, server **tetap start dan API tetap
jalan normal**; hanya path frontend yang membalas **404 error envelope
JSON** (dengan peringatan di log saat startup). Jadi build frontend dulu
sebelum `cargo run` untuk pemakaian normal, tapi API tidak ikut tumbang
kalau dist belum ada.

### 3. Mode development frontend

Untuk utak-atik dashboard dengan hot reload, jalankan backend dan Vite
dev server berdampingan. Vite mem-proxy request `/api` ke backend, jadi
dashboard dev tetap bicara ke API yang sama (proxy Vite, atau CORS API di bawah):

```bash
# terminal 1: backend
cargo run

# terminal 2: frontend dev server (proxy /api -> 127.0.0.1:3000)
cd frontend
npm ci
npm run dev
```

Buka URL yang dicetak Vite (biasanya `http://127.0.0.1:5173`). Untuk
produksi/demo, pakai cara nomor 2: build sekali, backend menyajikan
semuanya dari satu port.

### 4. Wrapper operasional (`./restapirust.sh`)

Untuk operasi sehari-hari tersedia wrapper bash di root proyek:

```bash
./restapirust.sh build          # build frontend + backend release (auto-build saat start bila belum ada)
./restapirust.sh start          # jalankan server di background + tulis PID/log ke .run/
./restapirust.sh status         # cek proses dan health check
./restapirust.sh logs -f        # lihat log server (Ctrl+C untuk keluar)
./restapirust.sh restart        # stop lalu start
./restapirust.sh stop           # hentikan server
./restapirust.sh health         # panggil GET /api/health
./restapirust.sh run            # jalankan server di foreground
./restapirust.sh dev            # backend cargo run + Vite dev server (hot reload)
./restapirust.sh test           # npm run check + cargo fmt --check + clippy + cargo test
```

Konfigurasi wrapper mengikuti environment atau file `.env` di root proyek
(`HOST`, `PORT`, `DEV_HOST`, `LINES`; file env lain bisa lewat `ENV_FILE=path`).
Contoh: `PORT=8080 ./restapirust.sh start`. File runtime ada di `.run/`
(`restapirust.pid` dan `restapirust.log`) dan sudah di-ignore git.

## Konfigurasi environment

Semua pengaturan dibaca dari environment variable saat startup
(`src/modules/config.rs`, default limit di `src/modules/limit.rs`).
Variabel yang tidak diset atau kosong memakai default; nilai yang diset
tapi tidak valid (bukan angka, di luar range, IP rusak, boolean tidak
dikenal, origin CORS rusak) membuat server **gagal start** (panic dengan pesan error), bukan
diam-diam pakai default. Satuan rate limit adalah **request per menit**,
dengan token bucket: burst awal sebesar limit, refill `limit/60` token
per detik. Kelasnya: `list` hanya `GET /api/items`; `read` untuk
GET/HEAD/OPTIONS/TRACE API lain (termasuk `GET /api/endpoints`); `write`
untuk method API lain (POST/PUT/PATCH/DELETE). `GET /api/health` dan
semua path non-API (frontend/statis) bebas rate limit. Nilai `0` pada
limit rate/konkurensi sah dan berarti menolak semua request kelas itu.

| Variable | Default | Range / format | Keterangan |
| --- | --- | --- | --- |
| `HOST` | `127.0.0.1` | IP (IPv6 boleh bentuk `[::1]`) atau `localhost` | Alamat bind. Hostname lain ditolak. `0.0.0.0` membuka akses dari luar mesin; ingat belum ada auth. |
| `PORT` | `3000` | `0`-`65535` | Port server. `0` = port bebas pilihan OS. |
| `STATIC_DIR` | tidak diset (cari otomatis) | path folder | Folder hasil build frontend yang disajikan di root `/`. Tidak diset = cari `frontend/dist` relatif CWD lalu ancestor executable. Hilang/tanpa `index.html` = frontend 404 envelope, API tetap jalan (lihat Cara menjalankan). |
| `RUST_LOG` | `info` | filter `tracing` | Level/filter log, misalnya `debug` atau `rust_axum_rest_api=debug,tower_http=info`. |
| `CORS_ALLOWED_ORIGINS` | `*` | `*` sendirian, atau daftar origin `http(s)://host[:port]` dipisah koma tanpa path | Origin yang boleh membaca API dari browser cross-origin. Default `*` = semua origin **tanpa credentials**. Origin spesifik dicocokkan persis (scheme+host+port); credentials tidak pernah diaktifkan. Contoh: `https://app.example.com,http://localhost:5173`. Nilai rusak (path, userinfo, wildcard subdomain, `*` dicampur origin lain) membuat server gagal start. |
| `RATE_LIMIT_ENABLED` | `true` | `true`/`false`/`1`/`0`/`yes`/`no`/`on`/`off` | Saklar utama rate limit. `false` mematikan semua limit per menit di bawah (limit konkurensi tetap jalan). |
| `RATE_LIMIT_READ_PER_MINUTE` | `1200` | `0`-`1000000` | Batas baca per IP: GET/HEAD/OPTIONS/TRACE API selain list dan health. |
| `RATE_LIMIT_LIST_PER_MINUTE` | `300` | `0`-`1000000` | Batas daftar per IP: hanya `GET /api/items` (paling mahal: scan + pagination). |
| `RATE_LIMIT_WRITE_PER_MINUTE` | `60` | `0`-`1000000` | Batas tulis per IP: POST/PUT/PATCH/DELETE dan method API lain. |
| `RATE_LIMIT_GLOBAL_PER_MINUTE` | `6000` | `0`-`1000000` | Batas total semua request API terlimit dari semua IP. |
| `RATE_LIMIT_GLOBAL_WRITE_PER_MINUTE` | `300` | `0`-`1000000` | Batas total request tulis dari semua IP. |
| `TRUSTED_PROXY_IPS` | kosong | daftar IP persis dipisah koma (tanpa CIDR) | IP proxy yang boleh dipercaya header `X-Forwarded-For`-nya. Kosong = tidak percaya siapa pun (lihat Trust boundary). |
| `TRUST_PROXY_HOPS` | `1` | `0`-`10` | Entri ke-berapa dari kanan rantai `X-Forwarded-For` yang dianggap IP client, hanya bila peer ada di `TRUSTED_PROXY_IPS`. `0` = abaikan XFF sama sekali. Default `1` tidak membuka apa pun selama `TRUSTED_PROXY_IPS` kosong. |
| `LIMIT_MAX_BODY_BYTES` | `16384` (16 KiB) | `0`-`16777216` (16 MiB) | Ukuran body request maksimum. Lewat batas -> `413`. |
| `LIMIT_REQUEST_TIMEOUT_SECS` | `10` | `0`-`3600` | Timeout satu request (semua path) dalam detik. Lewat batas -> `504 GATEWAY_TIMEOUT`. |
| `LIMIT_MAX_CONCURRENT` | `32` | `0`-`100000` | Request API bersamaan maksimum, global. Penuh -> `503` (tidak mengantre). Path non-API tidak dibatasi. |
| `LIMIT_MAX_CONCURRENT_PER_IP` | `16` | `0`-`100000` | Request API bersamaan maksimum per IP. Penuh -> `503`. |
| `LIMIT_MAX_CONCURRENT_LIST` | `8` | `0`-`100000` | Request `GET /api/items` bersamaan maksimum. Penuh -> `503`. |
| `LIMIT_MAX_ITEMS` | `10000` | `0`-`1000000` | Kapasitas store item in-memory. Penuh -> `507` saat membuat item baru. |
| `LIMIT_MAX_PER_PAGE` | `100` | `1`-`10000` | Nilai `per_page` maksimum yang diterima di daftar item. |
| `LIMIT_MAX_TRACKED_IPS` | `10000` | `0`-`1000000` | Maksimum IP yang dilacak bucket-nya; IP baru di atas batas berbagi bucket overflow bersama, dan entri tak aktif > 180 detik disapu berkala. |

Response API yang terlimit membawa header `X-RateLimit-Limit`,
`X-RateLimit-Remaining`, dan `X-RateLimit-Reset`; penolakan `429` juga
membawa `Retry-After`. Respons `413` body-limit juga membawa header
`X-RateLimit-*` karena request-nya sudah mengonsumsi kuota tulis
sebelum ditolak.

CORS berlaku untuk semua path `/api/*`: preflight `OPTIONS` (dengan
header `Origin` dan `Access-Control-Request-Method`) dijawab seragam
untuk endpoint mana pun, termasuk yang tidak mendaftarkan `OPTIONS`
sendiri, lengkap dengan header `Allow` dari registry (items tetap
`GET, POST, OPTIONS` / `GET, PUT, PATCH, DELETE, HEAD, OPTIONS`).
`OPTIONS` biasa tanpa header preflight tidak berubah: items `204` +
`Allow`, endpoint lain `405` + `Allow`. Method yang diizinkan
`GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS, TRACE`; header request
yang diizinkan `content-type` dan `x-request-id`; header respons yang
diekspos ke JavaScript adalah `x-request-id`, `x-ratelimit-limit`,
`x-ratelimit-remaining`, `x-ratelimit-reset`, dan `retry-after`.

Contoh menjalankan dengan pengaturan sendiri:

```bash
HOST=0.0.0.0 PORT=8080 RATE_LIMIT_WRITE_PER_MINUTE=30 cargo run
```

### Trust boundary: IP client dan `X-Forwarded-For`

Rate limit dan limit per IP butuh tahu IP client yang sebenarnya. Di sini
aturannya sengaja ketat:

- **Default tidak percaya `X-Forwarded-For` sama sekali.** IP client yang
  dipakai limiter adalah IP koneksi TCP langsung. Header XFF dari client
  biasa diabaikan, jadi client tidak bisa memalsukan IP untuk menghindari
  rate limit.
- XFF hanya dibaca bila **kedua** syarat terpenuhi: IP koneksi langsung
  ada di `TRUSTED_PROXY_IPS`, dan `TRUST_PROXY_HOPS` lebih dari `0`
  (default-nya `1`, jadi syarat penentunya adalah daftar proxy tepercaya;
  selama daftar itu kosong XFF selalu diabaikan). Saat itu IP client
  diambil dari entri ke-`TRUST_PROXY_HOPS` dari kanan rantai XFF.
  Parsing-nya ketat: satu entri rusak/kosong atau rantai lebih pendek
  dari jumlah hop membuat seluruh header diabaikan dan IP peer dipakai.
  IPv6 dikelompokkan per /64 dan IPv4-mapped IPv6 dinormalisasi ke IPv4,
  supaya satu pelanggan tidak dapat bucket terpisah per alamat.
- Jadi di belakang reverse proxy/tunnel yang sah, isi `TRUSTED_PROXY_IPS`
  dengan IP proxy itu (`TRUST_PROXY_HOPS` default `1`; sesuaikan bila
  proxy berantai lebih dari satu). Tanpa itu, semua request terlihat datang dari IP proxy yang
  sama dan berbagi satu jatah rate limit per IP. Itu perilaku aman yang
  disengaja, bukan bug.
- Jangan isi `TRUSTED_PROXY_IPS` dengan jaringan yang tidak kamu kendalikan:
  siapa pun dari IP itu bisa mengarang XFF dan menyamar jadi IP lain di
  mata limiter.

## Daftar endpoint

Ada **33 endpoint API** di katalog registry: **4** `system`, **9** `items`,
**4** `downloader`, **6** `search`, **4** `facts`, dan **6** `tools` —
saat ini `category` selalu sama dengan nama `plugin` pemiliknya. Daftar
resminya beserta metadata parameter bisa dilihat langsung dari server
lewat `GET /api/endpoints` (dan di tab API Explorer dashboard). Root
dashboard `GET /` **di luar katalog**: itu file statis frontend, bukan
endpoint API, jadi tidak muncul di `/api/endpoints`.

| Method | Path | Parameter | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api` | - | Info dasar API (pengganti `GET /` JSON yang lama). |
| `GET` | `/api/health` | - | Health check, buat memastikan server hidup. |
| `GET` | `/api/endpoints` | Query opsional (string): `method`, `plugin`, `category`, `search` | Daftar semua endpoint + parameter + method dari registry. Filter digabung AND; `method` case-insensitive, nilai tak dikenal -> `400`; query tak dikenal -> `400`. |
| `TRACE` | `/api/system/trace` | - | Info trace request yang aman (tanpa echo header, lihat Keputusan desain). |
| `GET` | `/api/downloader/tiktok` | Query: `url` (wajib), `hd` (bool, default `true`) | Ekstrak metadata + link video TikTok tanpa watermark/HD, cover, statistik, dan audio; fallback oEmbed. |
| `GET` | `/api/downloader/youtube` | Query: `url` (wajib) | Metadata YouTube, thumbnail sampai maxres, embed URL, format stream langsung bila tersedia. |
| `GET` | `/api/downloader/extract` | Query: `url` (wajib), `max_links` (integer 1..=100, default 25) | Ekstrak OpenGraph, video/audio/gambar, dan tautan file dari halaman web atau URL file langsung. |
| `GET` | `/api/downloader/probe` | Query: `url` (wajib) | Inspeksi header/redirect/MIME/ukuran/`Content-Disposition`/Range tanpa mengunduh file. |
| `GET` | `/api/search/wikipedia` | Query: `q` (wajib), `lang` (`id`\|`en`\|`ms`\|`ja`\|`es`\|`fr`\|`de`, default `id`), `limit` (1..=25, default 10) | Cari artikel Wikipedia multibahasa dengan cuplikan bersih. |
| `GET` | `/api/search/github` | Query: `q` (wajib), `sort` (`best-match`\|`stars`\|`forks`\|`updated`), `limit` (1..=25) | Cari repositori GitHub publik (stars, forks, bahasa, topik). |
| `GET` | `/api/search/crates` | Query: `q` (wajib), `limit` (1..=25) | Cari crate Rust di crates.io (versi, deskripsi, unduhan, repo/docs). |
| `GET` | `/api/search/music` | Query: `q` (wajib), `media` (`music`\|`podcast`\|`musicVideo`\|`audiobook`), `limit` (1..=25) | Cari musik/podcast iTunes + artwork dan preview 30 detik. |
| `GET` | `/api/search/books` | Query: `q` (wajib), `limit` (1..=25) | Cari buku OpenLibrary (penulis, tahun, ISBN, cover). |
| `GET` | `/api/search/dictionary` | Query: `word` (wajib) | Definisi bahasa Inggris, fonetik, audio, contoh, dan sinonim. |
| `GET` | `/api/facts/search` | Query: `q` (wajib), `lang` (`all`\|`id`\|`en`), `category` (`sains`\|`sejarah`\|`teknologi`\|`alam`\|`budaya`\|`unik`), `include_wiki` (bool), `limit` (1..=30) | Cari fakta terkurasi ID/EN + ringkasan Wikipedia. |
| `GET` | `/api/facts/random` | Query: `lang` (`all`\|`id`\|`en`), `category`, `source` (`auto`\|`curated`\|`live`) | Ambil satu fakta unik acak. |
| `GET` | `/api/facts/onthisday` | Query: `month` (1..=12), `day` (1..=31), `kind` (`events`\|`births`\|`deaths`\|`holidays`), `lang` (`en`\|`id`), `limit` (1..=25) | Peristiwa sejarah pada tanggal tertentu (default hari ini UTC). |
| `GET` | `/api/facts/quotes` | Query: `q` (opsional), `lang`, `limit` (1..=20) | Cari atau ambil kutipan inspiratif/teknologi/sains. |

Catatan bentuk respons `search`/`facts`/`downloader`: hasil list
(`search/*` kecuali `dictionary`, `facts/search|onthisday|quotes`) selalu
punya `data.items` + `data.total` kanonik dan `meta: {limit, returned, total}`;
key lama (`results`/`crates`/`books`/`quotes`/`entries`/`total_count`/
`total_hits`/`num_found`) tetap ada. Hasil fallback/terdegradasi (mis. TikTok
oEmbed, probe HEAD->Range atau status non-2xx, wiki/live facts tak tersedia)
ditandai `meta.degraded: true` (+ `meta.upstream_status` bila relevan) tanpa
mengubah `data`. Error upstream tidak membocorkan preview body (hanya
`details.upstream_status`); upstream `429` diteruskan sebagai `429` +
`Retry-After`, non-2xx lain `502 UPSTREAM_ERROR`, dan total waktu satu
operasi upstream (redirect + fallback) dibatasi budget 8,5 detik -> lewat
budget `504 UPSTREAM_TIMEOUT`.
| `GET` | `/api/tools/qr` | Query: `text` (wajib, maks 1000), `format` (`json`\|`svg`), `size` (128..=1024) | QR Code SVG + Data URI + ASCII (JSON) atau gambar SVG langsung. |
| `POST` | `/api/tools/hash` | Body: `text` (wajib), `algorithm` (`all`\|`sha256`\|`sha384`\|`sha512`\|`hmac-sha256`), `secret` (wajib untuk HMAC) | Digest hex & base64. |
| `POST` | `/api/tools/encode` | Body: `input` (wajib), `mode` (`base64-*`, `base64url-*`, `hex-*`, `url-*`, `jwt-decode`) | Encode/decode dan inspeksi JWT tanpa verifikasi tanda tangan. |
| `GET` | `/api/tools/password` | Query: `format` (`password`\|`uuid`\|`hex`\|`passphrase`), `length` (6..=128), `count` (1..=20), `symbols`/`numbers`/`uppercase` (bool) | Generator CSPRNG + estimasi entropi. |
| `POST` | `/api/tools/text` | Body: `text` (wajib), `operation` (`analyze`\|`slug`\|`cases`\|`clean`), `deduplicate_lines` (bool) | Statistik teks, slug, konversi huruf, pembersih baris. |
| `GET` | `/api/tools/time` | Query: `input` (opsional; `now`, unix detik/ms, RFC3339, `YYYY-MM-DD`) | Konversi ke UTC/WIB/WITA/WIT + weekday/kabisat. |
| `GET` | `/api/items` | Query opsional: `page` (integer, default 1), `per_page` (integer, default 20, 1..`LIMIT_MAX_PER_PAGE`), `search` (string, maks 100 char), `sort` (`id`\|`name`\|`quantity`\|`created_at`, default `id`), `order` (`asc`\|`desc`, default `asc`), `tag` (string, maks 50 char, filter tag eksak case-insensitive), `has_description` (`true`\|`false`) | Daftar item dengan pagination, pencarian substring case-insensitive (name/description/tags), dan pengurutan. |
| `POST` | `/api/items` | Body JSON: `name` (string, **wajib**, maks 100 char), `description` (string/null, opsional, maks 500), `quantity` (integer, opsional, default 0, maks 1.000.000), `tags` (array string, opsional, default `[]`, maks 10 x 50 char) | Buat item baru -> `201` + header `Location: /api/items/{id}`. |
| `GET` | `/api/items/{id}` | Path: `id` (integer positif, wajib) | Ambil satu item; tidak ada -> `404`. |
| `PUT` | `/api/items/{id}` | Path: `id`; body sama seperti POST (`name` wajib, sisanya opsional) | Full replace: field opsional yang hilang jadi default/null. Id tidak ada -> `404` (PUT di sini tidak membuat resource baru). |
| `PATCH` | `/api/items/{id}` | Path: `id`; body JSON opsional semua: `name`, `description`, `quantity`, `tags` | Ubah sebagian field. Minimal satu field efektif; `description: null` menghapus deskripsi. Body kosong -> `422`. |
| `DELETE` | `/api/items/{id}` | Path: `id` | Hapus item -> `204 No Content` tanpa body. Tidak ada (termasuk DELETE kedua) -> `404`. |
| `HEAD` | `/api/items/{id}` | Path: `id` | Header saja (`content-type`, `content-length` sebesar body GET, `x-item-id`), tanpa body. Tidak ada -> `404` tanpa body. |
| `OPTIONS` | `/api/items` | - | `204` + header `Allow: GET, POST, OPTIONS` dan `Accept-Patch: application/json`. |
| `OPTIONS` | `/api/items/{id}` | Path: `id` | `204` + header `Allow: GET, PUT, PATCH, DELETE, HEAD, OPTIONS` dan `Accept-Patch: application/json`. Tidak memeriksa keberadaan item. |

Di luar katalog:

| Method | Path | Keterangan |
| --- | --- | --- |
| `GET`/`HEAD` | `/` dan aset statis | Dashboard Svelte dari direktori statis. Path SPA tanpa ekstensi jatuh ke `index.html`; aset berekstensi yang hilang -> `404` envelope; path API tak dikenal -> `404` envelope JSON, bukan dashboard; method non-API selain GET/HEAD -> `405` + `Allow: GET, HEAD`. `/assets/*` di-cache `public, max-age=31536000, immutable`, file lain `no-cache`. Bila direktori statis hilang, path frontend -> `404` envelope dan API tetap jalan. |

Filter `GET /api/endpoints` bisa digabung, semuanya AND:

```bash
# semua endpoint GET di kategori items yang mengandung kata "item"
curl "http://127.0.0.1:3000/api/endpoints?method=GET&category=items&search=item"

# per plugin saja
curl "http://127.0.0.1:3000/api/endpoints?plugin=items"
```

Contoh body untuk `POST`/`PUT` item:

```json
{
  "name": "Kopi arabika",
  "description": "Biji kopi sangrai medium",
  "quantity": 12,
  "tags": ["kopi", "minuman"]
}
```

Untuk `PATCH`, kirim field yang berubah saja, misalnya:

```json
{
  "quantity": 10
}
```

## Format response

Response JSON memakai **envelope** yang konsisten, biar client cukup
menangani satu bentuk saja.

### Sukses

```json
{
  "success": true,
  "data": {
    "id": 1,
    "name": "Kopi arabika",
    "description": "Biji kopi sangrai medium",
    "quantity": 12,
    "tags": ["kopi", "minuman"],
    "created_at": 1765684800,
    "updated_at": 1765684800
  },
  "meta": { "request_id": "req-18f2a1b2c3d-4" }
}
```

`created_at`/`updated_at` adalah unix seconds. Semua response API
membawa header `x-request-id` dan `x-content-type-options: nosniff`;
envelope JSON (sukses maupun error) juga membawa nilai yang sama di
`meta.request_id` untuk korelasi log. `meta` lain yang sudah ada
(mis. `meta.pagination` di bawah) dipertahankan, `request_id` hanya
ditambahkan di sebelahnya. Pengecualian body: `204` dan `HEAD` tidak
punya body, jadi `request_id`-nya hanya di header.

Untuk response daftar (list), `data` berisi array dan ada `meta` untuk info
pagination:

```json
{
  "success": true,
  "data": [
    {
      "id": 1,
      "name": "Kopi arabika",
      "description": "Biji kopi sangrai medium",
      "quantity": 12,
      "tags": ["kopi", "minuman"],
      "created_at": 1765684800,
      "updated_at": 1765684800
    }
  ],
  "meta": {
    "pagination": {
      "page": 1,
      "per_page": 20,
      "total": 1,
      "total_pages": 1
    },
    "request_id": "req-18f2a1b2c3d-5"
  }
}
```

Pengecualian: `DELETE` dan `OPTIONS` yang sukses membalas
`204 No Content` tanpa body, jadi tidak ada envelope. `HEAD` juga tanpa
body, sesuai aturan HTTP (`Content-Length`-nya sama dengan body GET
yang setara, termasuk `meta.request_id`). Dashboard dan aset statis
di root juga bukan envelope, itu file frontend biasa.

`Cache-Control` per route (hanya sukses `GET` yang bisa publik;
error 4xx/5xx selalu `no-store`):

| Route | `Cache-Control` |
| --- | --- |
| `GET /api/endpoints` | `public, max-age=300` |
| `GET /api` | `public, max-age=60` |
| `GET /api/search/*`, `GET /api/facts/* selain random/quotes`, `GET /api/downloader/*` | `public, max-age=60` |
| `GET /api/tools/qr?format=svg` | `public, max-age=86400` |
| `GET /api/health`, `GET /api/tools/password`, items, tools lain | `no-store` |
| Semua mutasi (POST/PUT/PATCH/DELETE), HEAD/OPTIONS/TRACE, error | `no-store` |

### Error

```json
{
  "success": false,
  "error": {
    "code": "NOT_FOUND",
    "message": "item 1 not found",
    "details": { "id": 1 }
  },
  "meta": { "request_id": "req-18f2a1b2c3d-6" }
}
```

- `code`: kode error yang stabil dan bisa dicek program, jangan bergantung
  pada teks `message`.
- `message`: penjelasan singkat yang enak dibaca manusia.
- `details` (opsional) berisi konteks terstruktur.
- `meta.request_id` sama dengan header `x-request-id`, tempatnya sama
  seperti envelope sukses (level atas, sejajar `error`).

Error validasi menyertakan daftar per field di `details.errors`, tiap
entri berbentuk `{field, code, message}` supaya client bisa menandai field
yang salah tanpa menebak dari teks:

```json
{
  "success": false,
  "error": {
    "code": "VALIDATION_ERROR",
    "message": "request validation failed",
    "details": {
      "errors": [
        { "field": "name", "code": "REQUIRED", "message": "name is required" },
        { "field": "quantity", "code": "OUT_OF_RANGE", "message": "quantity must be between 0 and 1000000" }
      ]
    }
  }
}
```

`field` adalah nama field yang bermasalah, `code` kode stabil per jenis
pelanggaran (misalnya wajib diisi, kepanjangan, di luar range, tipe salah,
field tak dikenal), dan `message` penjelasan manusianya. Satu request bisa
mengembalikan beberapa entri sekaligus. Khusus query, error key tak
dikenal/duplikat dan error nilai dilaporkan sekaligus dalam satu
`400`: `GET /api/items?page=0&per_page=9999&foo=1` mengembalikan
error untuk `page`, `per_page`, dan `foo` sekaligus.

### Peta status HTTP

| Status | Artinya di API ini |
| --- | --- |
| `200` | Sukses baca/ubah (GET, PUT, PATCH, TRACE). |
| `201` | Item baru dibuat (POST), plus header `Location`. |
| `204` | Sukses tanpa body (DELETE, OPTIONS). |
| `400` | Request tidak bisa diparse: JSON rusak, query/path param tak terparse (`page=abc`, `id=0`), filter katalog tak dikenal. |
| `404` | Route atau item tidak ada. |
| `405` | Method salah untuk path yang ada, plus header `Allow`. |
| `504` | Request melewati `LIMIT_REQUEST_TIMEOUT_SECS` (`GATEWAY_TIMEOUT`; server gagal menyelesaikan tepat waktu, bukan 408 yang berarti client terlalu lama mengirim). |
| `413` | Body melewati `LIMIT_MAX_BODY_BYTES`. |
| `415` | Content-Type bukan JSON untuk endpoint berbody. |
| `422` | JSON/query valid secara sintaks tapi isinya ditolak validasi; lihat `details.errors`. |
| `429` | Rate limit per menit terlampaui (per IP atau global). Ikuti header `Retry-After` (token bucket refill bertahap, bukan jendela menit kaku). |
| `500` | Error internal, pesan generik (detail hanya di log server). |
| `503` | Limit konkurensi penuh (global, per IP, atau khusus list). Request ditolak cepat, bukan diantrekan; coba lagi sebentar lagi. |
| `507` | Store item penuh (`LIMIT_MAX_ITEMS` tercapai). |

Batas pengaman ringkasnya: `429` untuk terlalu sering, `413` untuk body
kegedean, `503` untuk terlalu banyak request bersamaan, `504` untuk
request yang melewati timeout server. Semuanya bisa diatur lewat environment di tabel
konfigurasi.

## Contoh curl

Contoh di bawah mengasumsikan server jalan di `127.0.0.1:3000`. Ganti `1`
dengan `id` item yang sebenarnya.

```bash
# Info API dan health check (root / sekarang dashboard, bukan JSON)
curl http://127.0.0.1:3000/api
curl http://127.0.0.1:3000/api/health

# Daftar endpoint, difilter method + kategori + kata kunci
curl "http://127.0.0.1:3000/api/endpoints?method=GET&category=items&search=item"

# Daftar item dengan pagination, pencarian, dan pengurutan
curl "http://127.0.0.1:3000/api/items?page=1&per_page=20&search=kopi&sort=name&order=asc"

# Satu item
curl http://127.0.0.1:3000/api/items/1

# Buat item
curl -X POST http://127.0.0.1:3000/api/items \
  -H "Content-Type: application/json" \
  -d '{"name": "Kopi arabika", "description": "Biji kopi sangrai medium", "quantity": 12, "tags": ["kopi", "minuman"]}'

# Ganti item secara penuh (hanya name yang wajib; sisanya jadi default/null)
curl -X PUT http://127.0.0.1:3000/api/items/1 \
  -H "Content-Type: application/json" \
  -d '{"name": "Kopi robusta", "description": "Biji kopi sangrai dark", "quantity": 8, "tags": ["kopi"]}'

# Ubah sebagian field
curl -X PATCH http://127.0.0.1:3000/api/items/1 \
  -H "Content-Type: application/json" \
  -d '{"quantity": 10}'

# Hapus (sukses = 204 tanpa body; tambah -i untuk lihat header)
curl -X DELETE http://127.0.0.1:3000/api/items/1

# HEAD: header saja
curl -I http://127.0.0.1:3000/api/items/1

# OPTIONS: lihat header Allow
curl -i -X OPTIONS http://127.0.0.1:3000/api/items
curl -i -X OPTIONS http://127.0.0.1:3000/api/items/1

# Preflight CORS (seragam untuk semua /api/*, termasuk non-items)
curl -i -X OPTIONS http://127.0.0.1:3000/api/search/wikipedia \
  -H "Origin: https://example.com" \
  -H "Access-Control-Request-Method: GET" \
  -H "Access-Control-Request-Headers: content-type, x-request-id"

# TRACE diagnostik (tanpa echo header)
curl -X TRACE http://127.0.0.1:3000/api/system/trace
```

Catatan TRACE di deploy publik: aplikasi mendukung `TRACE
/api/system/trace`, tapi edge/proxy di depannya bisa menolak method TRACE
sebelum sampai ke aplikasi. Di deploy Instabox saat ini, TRACE dari luar
dibalas `405` oleh edge, jadi endpoint ini praktis hanya bisa diuji lokal
atau langsung ke port aplikasi. Itu perilaku edge, bukan bug aplikasi.

## Menambah plugin baru

Plugin dikelompokkan per **kategori folder** di `src/plugins/`. Ikuti
langkah ini supaya route dan metadata endpoint selalu sinkron:

1. **Buat folder kategori baru**, misalnya `src/plugins/xxx/` dengan
   `mod.rs`, `routes.rs`, dan `handlers.rs`. Tambahkan `types.rs` untuk
   tipe request/response dan `service.rs` untuk logika/store bila perlu,
   mengikuti pola `items/`.
2. **Deklarasikan modulnya** di `src/plugins/mod.rs`: tambah `pub mod xxx;`.
3. **Implementasikan trait `Plugin`** di `mod.rs` kategori itu: `name()`
   mengembalikan nama plugin, `register()` memanggil fungsi pendaftaran
   route dari `routes.rs`.
4. **`routes.rs` berisi panggilan `builder.route(meta, handler)`** (plus
   konstruktor metadata-nya, seperti di `items/routes.rs`), satu per
   endpoint. Tidak ada logika handler di file itu: handler tinggal di
   `handlers.rs`, metadata (`EndpointMeta` termasuk `category` dan
   `ParamDef` per parameter) dideklarasikan bersamaan dengan handler-nya
   dalam satu panggilan `builder.route(...)`. Method dan path route
   diambil loader dari `meta`, jadi handler tidak bisa terlayani di method
   lain dari yang tertulis di katalog. Parameter lokasi `path` di metadata
   harus persis cocok dengan capture di path template, dan `meta.plugin`
   harus sama dengan `name()` plugin.
5. **Tambahkan plugin ke daftar di `src/lib.rs`**: import tipenya lalu
   masukkan ke daftar yang diberikan ke loader di dalam `build_app()`.
6. **Jalankan dan cek**: `cargo run`, lalu buka
   `GET /api/endpoints?category=xxx` untuk memastikan endpoint barumu
   muncul dengan metadata yang benar, dan coba panggil endpoint-nya
   langsung.

Catatan penting: registrasi yang konflik **ditolak dengan error saat
startup**, bukan panic dan bukan diam-diam tertimpa: duplikat method+path,
template ekuivalen (`/items/{id}` vs `/items/{name}`), path tidak valid,
parameter path yang tidak cocok dengan template, nama plugin duplikat, dan
`meta.plugin` yang beda dari nama plugin. Perbaiki salah satunya, misalnya
dengan mengganti path-nya.

Jangan taruh rahasia di `example`/`default` `ParamDef`: metadata itu
dipublikasikan apa adanya lewat `GET /api/endpoints`, dan dashboard
menampilkannya ke siapa pun yang membuka root.

## Keputusan desain

- **Registry sebagai satu sumber kebenaran.** Handler, metadata, dan
  `ParamDef` didaftarkan bersamaan lewat `builder.route(...)`; loader
  membangun route dari `meta.method` + `meta.path` dan memvalidasi
  metadata (duplikat, template konflik, parameter path vs capture, nama
  plugin) sebelum router jadi. `GET /api/endpoints` membaca registry yang
  sama, dan header `Allow` OPTIONS/405 diturunkan darinya. `GET` tidak
  ikut melayani `HEAD`; HEAD hanya ada di path yang mendaftarkannya.
- **Frontend di root, API di `/api`.** Dashboard statis disajikan dari
  `STATIC_DIR` di `/`, semua endpoint JSON di bawah `/api`, dan info API
  pindah dari `GET /` ke `GET /api` (breaking change, lihat Cara
  menjalankan). Root frontend sengaja di luar katalog registry karena
  bukan endpoint API.
- **State masih terpusat (keputusan sadar).** `AppState` di core menyimpan
  registry, konfigurasi/limit, dan store plugin contoh `items`. Plugin
  route/metadata baru tidak perlu menyentuh core, tapi plugin yang butuh
  store sendiri saat ini menambah field di `AppState`; isolasi state
  per-plugin belum dibangun.
- **Batas pengaman bawaan dan bisa diatur.** Rate limit per menit
  (baca/list/tulis per IP plus global), limit konkurensi (global, per IP,
  khusus list), batas body, timeout, kapasitas store, dan batas IP yang
  dilacak, semuanya dari environment dengan default aman untuk demo.
  Pelanggaran dibalas jujur: `429`, `503`, `413`, `504`, `507`. Ini
  pengaman demo, bukan pengganti auth untuk produksi.
- **CORS, cache, dan `request_id` di core, bukan per handler.** Satu
  middleware CORS (`tower-http`) untuk semua `/api/*` dengan origin
  dari `CORS_ALLOWED_ORIGINS` (default `*` tanpa credentials, spesifik
  exact-match, rusak = gagal start); preflight seragam termasuk
  endpoint non-items, `OPTIONS` biasa tetap milik handler/loader.
  `Cache-Control` diputuskan per route di middleware yang sama dengan
  header keamanan: katalog/info/search/facts/downloader/QR-SVG publik
  terbatas, health/password/items/mutasi/error `no-store`.
  `meta.request_id` disuntikkan middleware terluar ke envelope sukses
  dan error (menggabungi `meta` yang ada), jadi handler tidak perlu
  tahu id request. Konsekuensi yang disadari: respons publik yang
  ter-cache membawa `meta.request_id` request pertama yang mengisi
  cache; header `x-request-id` per request tetap yang otoritatif
  untuk korelasi.
- **Error query teragregasi lintas guard dan extractor.** Query guard
  tidak lagi menolak `GET` berkey tak dikenal/duplikat sebelum
  extractor sempat memvalidasi nilai; error guard dititipkan dan
  digabungkan extractor `ValidatedQuery` dalam satu `400` (tanpa
  dobel untuk masalah yang sama). Method mutasi tetap ditolak guard
  sebelum handler jalan.
- **Tidak percaya `X-Forwarded-For` secara default.** IP client untuk
  limiter adalah IP koneksi langsung, kecuali proxy-nya terdaftar di
  `TRUSTED_PROXY_IPS` dan `TRUST_PROXY_HOPS` diisi. Detailnya di bagian
  Trust boundary.
- **TRACE yang aman, tanpa echo header.** `TRACE /api/system/trace` tidak
  memantulkan header request apa adanya, karena header bisa berisi data
  sensitif seperti cookie atau token otorisasi. Response-nya hanya berisi
  info trace yang aman ditampilkan. Di deploy publik edge bisa menolak
  TRACE dengan `405` sebelum sampai aplikasi.
- **`DELETE` membalas `204 No Content`.** Item sudah terhapus dan tidak ada
  data yang perlu dikembalikan, jadi body kosong memang yang paling jujur.
  Client cukup mengecek status code-nya.
- **Validasi `422` vs `400`.** `400 Bad Request` untuk request yang tidak
  bisa diparse: JSON rusak secara sintaks, query/path param tidak bisa
  diparsing (`page=abc`, `id=abc`, `id=0`). `422 Unprocessable Entity`
  untuk JSON yang sintaksnya benar tapi isinya ditolak, dengan rincian
  `details.errors[{field, code, message}]`: tipe field salah, field wajib
  hilang, field tak dikenal, `name` kosong, `quantity` negatif/di atas
  batas, `page=0`, body PATCH kosong. `415` bila content-type bukan JSON.
  Bedanya membantu client membedakan "request-ku rusak" dari "dataku
  ditolak".
- **Belum pakai OpenAPI/utoipa.** Metadata endpoint sudah lengkap di
  registry dan bisa dilihat lewat `GET /api/endpoints` serta dashboard,
  jadi untuk sekarang itu cukup. Menambah utoipa berarti dependensi dan
  anotasi tambahan di semua handler yang belum sebanding manfaatnya di
  tahap ini. Kalau nanti butuh dokumentasi OpenAPI beneran (misalnya buat
  generate client), registry yang ada adalah modal yang bagus untuk
  membangkitkannya.

## Cara test dan build

Dari folder proyek:

```bash
# frontend
cd frontend
npm ci
npm run build
cd ..

# backend: format, lint, test, build rilis
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Test mencakup semua method di resource items, katalog `/api/endpoints`
(termasuk metadata parameter persis per endpoint dan filter
method/plugin/category/search), penolakan duplikat/template konflik di
registry, bentuk error yang konsisten (400/404/405/413/415/422/429/504/
503), validasi `errors[{field,code,message}]` termasuk agregasi
query guard+extractor, CORS preflight/exact-origin, `meta.request_id`
di body sukses/error, `Cache-Control` per route, TRACE yang tidak
meng-echo header, serta plugin all-in-one (`tools`, `facts`, `search`,
`downloader`) dengan upstream tiruan offline dan proteksi SSRF.

Jumlah test final: **144 lulus, 0 gagal** (`cargo test`: lib 77,
all_in_one 4, api 35, frontend 8, limits 12, registry 8, plus 1 doc-test
ignored; suite frontend dan satu test limits butuh `frontend/dist`
hasil build). Ukuran bundle frontend terukur: sekitar 58 kB gzip total
(rincian di bagian Kenapa Svelte 5 + Vite).

## Deploy (dekstop, ringkas)

Deploy saat ini jalan di VM dekstop sebagai service systemd. Garis
besarnya:

1. Build frontend (`npm ci && npm run build` di `frontend/`) dan backend
   (`cargo build --release`), atau build di mesin lain lalu salin binary
   + `frontend/dist/` ke dekstop.
2. Taruh di `/data/home/RestApiRust` di dekstop, dengan `STATIC_DIR`
   menunjuk folder `dist` hasil build (atau letakkan `frontend/dist` di
   direktori kerja/ancestor executable supaya ketemu pencarian otomatis).
3. Service `restapi-rust.service` menjalankan binary di port `3000`
   dengan batas resource systemd (memori/CPU), restart otomatis bila mati.
4. Akses publik lewat URL Instabox untuk port 3000; dashboard di root URL
   itu, API di bawah `/api`.
5. Ingat batasnya: belum ada auth dan data in-memory, jadi URL publik =
   dashboard publik yang bisa menulis item, dan data reset tiap restart
   service. TRACE dari luar dibalas `405` oleh edge Instabox.

Detail unit systemd dan URL persisnya dikelola di luar repo ini; yang
penting untuk repo: binary rilis + `frontend/dist` + environment sesuai
tabel konfigurasi.
