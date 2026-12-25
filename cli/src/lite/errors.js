(() => {
  const report = window.__browserLitePageError;
  if (typeof report !== 'function') return;
  const send = (kind, reason, message, url, line, column) => {
    try {
      report(JSON.stringify({kind, message: String(message || reason),
        stack: String(reason?.stack || ''), url, line, column}));
    } catch {}
  };
  window.addEventListener('error', e => {
    if (e instanceof ErrorEvent)
      send('error', e.error, e.message, e.filename, e.lineno, e.colno);
  });
  window.addEventListener('unhandledrejection', e =>
    send('unhandledrejection', e.reason, null, location.href, 0, 0));
})();
