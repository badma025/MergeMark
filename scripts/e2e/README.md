# Driving the desktop app end to end

The real app (Rust backend, WebView2 window) driven over WebView2's DevTools port, on its own app identifier so it never touches a user's library. This found the October 2026 faults that no unit test had: hand-added questions failing since July, deleted questions staying on the worksheet, the editor preview without diagrams.

## Start the app

From the repository root:

```bash
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9333" npx tauri dev --config scripts/e2e/tauri.e2e.json
```

- `tauri.e2e.json` gives the run its own identifier (`com.mergemark.e2e`), so its library is separate.
- **Claude Code's desktop app on Windows (MSIX):** AppData seen from the session is virtualized, and Tauri canonicalizes a diagram's path into the package's `LocalCache` folder, which the default asset scope (`$APPDATA/**`) does not match: every diagram answers 403. The config adds that folder to the scope for this run only. Elsewhere the extra entry is harmless.
- Port 9222 may already be taken (Chrome); 9333 is used here.
- When the run is over, stop the `tauri dev`, `vite` and `target\debug\mergemark.exe` processes: a stopped task can leave them running, and the debug build then locks `pdfium.dll` for the next build.

## Drive it

```bash
node scripts/e2e/watch.mjs &                      # console errors, exceptions, failed loads -> scripts/e2e/events.jsonl
node scripts/e2e/cdp.mjs nav                       # (re)load http://localhost:1420/ (location.reload can land on about:blank)
node scripts/e2e/cdp.mjs eval "document.querySelectorAll('[data-question-card]').length"
node scripts/e2e/cdp.mjs evalfile some-script.js   # one JavaScript expression; async IIFEs are fine
node scripts/e2e/cdp.mjs shot out.png [760 900]    # screenshot, optionally at an emulated width and height
```

Things learned the hard way:
- **The file picker cannot be driven**, and `__TAURI_INTERNALS__.invoke` is read-only, so the dialog cannot be stubbed. Emit the drop event instead, which the import screen handles exactly as a real drop:
  `__TAURI_INTERNALS__.invoke('plugin:event|emit', { event: 'tauri://drag-drop', payload: { paths: [...], position: { x, y } } })`, with `x, y` the dropzone's centre times `devicePixelRatio`. A native "Open" dialog opened by mistake can be closed by posting `WM_CLOSE` to its `#32770` window.
- **After an import finishes the app switches to the Repository tab**, and the import screen ignores drops while hidden: click "Import PDF" again before the next drop.
- **Filter chips are buttons** (`button[aria-pressed]`); the paper dropdown also reads "All".
- **Card menus** (base-ui) open on pointer events: dispatch `pointerdown`, `mousedown`, `pointerup`, `mouseup`, `click` on `[data-slot=dropdown-menu-trigger]`.
- Cards far down the grid render lazily: their `innerText` is empty until scrolled into view.
- Compile PDF writes to the user's Downloads folder: list it before and after, and move the new PDFs out.
- In Git Bash, write scripts with backslashes (LaTeX, regexes, Windows paths) to a file with an editor, not a heredoc or an inline `node -e`: the shell drops backslashes.
