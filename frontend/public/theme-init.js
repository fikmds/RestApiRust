// Terapkan tema pilihan pengguna sebelum halaman digambar.
// Tanpa pilihan tersimpan, CSS mengikuti prefers-color-scheme.
(function () {
  try {
    var theme = window.localStorage.getItem('restapirust-theme');
    if (theme === 'dark' || theme === 'light') {
      document.documentElement.dataset.theme = theme;
    }
  } catch (error) {
    // localStorage bisa tidak tersedia (mode privat); abaikan.
  }
})();
