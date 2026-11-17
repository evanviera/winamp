import "./win98.css";

/**
 * Small Windows 98 widget kit for YTAmp's dialogs (Load Playlist, ...). The
 * dialogs live in the overlay next to the Winamp windows; overlay.ts makes
 * `.w98-window` elements catch the mouse.
 */

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, className?: string, text?: string) => {
  const e = document.createElement(tag);
  if (className) e.className = className;
  if (text != null) e.textContent = text;
  return e;
};
export { el };

export interface Dialog {
  root: HTMLDivElement;
  body: HTMLDivElement;
  close(): void;
  onClose: (() => void) | null;
}

let topZ = 1000;

/** A movable dialog window, centred near the top of the screen. */
export function openDialog(title: string, width: number, height: number): Dialog {
  const root = el("div", "w98-window w98-active");
  root.style.width = `${width}px`;
  root.style.height = `${height}px`;
  root.style.left = `${Math.round((window.innerWidth - width) / 2)}px`;
  root.style.top = `${Math.round(Math.max(40, (window.innerHeight - height) / 3))}px`;
  root.style.zIndex = String(++topZ);
  root.setAttribute("role", "dialog");
  root.setAttribute("aria-label", title);

  const bar = el("div", "w98-titlebar");
  bar.append(el("span", undefined, title));
  const closeButton = el("button", "w98-close", "×");
  closeButton.setAttribute("aria-label", "Close");
  bar.append(closeButton);
  const body = el("div", "w98-body");
  root.append(bar, body);

  const dialog: Dialog = {
    root,
    body,
    onClose: null,
    close() {
      root.remove();
      document.removeEventListener("pointerdown", activation, true);
      window.removeEventListener("focus", paint);
      window.removeEventListener("blur", paint);
      dialog.onClose?.();
    },
  };
  closeButton.addEventListener("click", () => dialog.close());

  // Drag by the title bar.
  bar.addEventListener("pointerdown", (e) => {
    if (e.target === closeButton) return;
    const dx = e.clientX - root.offsetLeft;
    const dy = e.clientY - root.offsetTop;
    bar.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => {
      root.style.left = `${Math.max(-width + 40, Math.min(window.innerWidth - 40, m.clientX - dx))}px`;
      root.style.top = `${Math.max(0, Math.min(window.innerHeight - 20, m.clientY - dy))}px`;
    };
    const up = () => {
      bar.removeEventListener("pointermove", move);
      bar.removeEventListener("pointerup", up);
    };
    bar.addEventListener("pointermove", move);
    bar.addEventListener("pointerup", up);
  });

  // Active (blue) title bar while the dialog is the window the user is in:
  // clicking a Winamp window or another app deactivates it, like Windows.
  let inside = true;
  const paint = () => root.classList.toggle("w98-active", inside && document.hasFocus());
  const activation = (e: Event) => {
    inside = root.contains(e.target as Node);
    if (inside) root.style.zIndex = String(++topZ);
    paint();
  };
  document.addEventListener("pointerdown", activation, true);
  window.addEventListener("focus", paint);
  window.addEventListener("blur", paint);
  queueMicrotask(paint);

  // Keys typed in a dialog are not Winamp hotkeys.
  root.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "Escape") dialog.close();
    // Access keys: Alt + the underlined letter (e.code, since Option+letter
    // types a symbol on a Mac).
    if (e.altKey && /^Key[A-Z]$/.test(e.code)) {
      const key = e.code.slice(3).toLowerCase();
      const target = root.querySelector<HTMLButtonElement>(`button[data-access-key="${key}"]:not(:disabled)`);
      if (target) {
        e.preventDefault();
        target.click();
      }
    }
  });

  document.body.append(root);
  return dialog;
}

/**
 * A push button. "&" marks the access key, underlined like Windows, so
 * "Add &Bookmark" is pressed with Alt+B (Option+B) anywhere in its dialog.
 */
export function button(label: string, onClick: () => void, isDefault = false) {
  const b = el("button", "w98-button" + (isDefault ? " w98-default" : ""));
  const amp = label.indexOf("&");
  if (amp >= 0 && amp < label.length - 1) {
    const key = el("u", undefined, label[amp + 1]);
    b.append(label.slice(0, amp), key, label.slice(amp + 2));
    b.dataset.accessKey = label[amp + 1].toLowerCase();
  } else {
    b.textContent = label;
  }
  b.addEventListener("click", onClick);
  return b;
}

export interface Tabs {
  root: HTMLDivElement;
  panel: HTMLDivElement;
  select(index: number): void;
  selected: number;
}

export function tabs(labels: string[], onSelect: (index: number) => void): Tabs {
  const root = el("div");
  root.style.display = "contents";
  const strip = el("div", "w98-tabs");
  strip.setAttribute("role", "tablist");
  const panel = el("div", "w98-tabpanel");
  const items = labels.map((label, i) => {
    const t = el("div", "w98-tab", label);
    t.setAttribute("role", "tab");
    t.addEventListener("pointerdown", () => api.select(i));
    strip.append(t);
    return t;
  });
  root.append(strip, panel);
  // Ctrl+Tab / Ctrl+Shift+Tab cycle the tabs, as in Windows property sheets.
  queueMicrotask(() =>
    root.parentElement?.closest(".w98-window")?.addEventListener("keydown", (e) => {
      const k = e as KeyboardEvent;
      // Ctrl+PageDown / Ctrl+PageUp work too (macOS can claim Ctrl+Tab).
      const step =
        k.ctrlKey && k.key === "Tab" ? (k.shiftKey ? -1 : 1)
        : k.ctrlKey && k.key === "PageDown" ? 1
        : k.ctrlKey && k.key === "PageUp" ? -1
        : 0;
      if (step) {
        k.preventDefault();
        api.select((api.selected + step + labels.length) % labels.length);
      }
    }),
  );
  const api: Tabs = {
    root,
    panel,
    selected: -1,
    select(index) {
      if (index === api.selected) return;
      api.selected = index;
      items.forEach((t, i) => {
        t.classList.toggle("w98-selected", i === index);
        t.setAttribute("aria-selected", String(i === index));
      });
      onSelect(index);
    },
  };
  return api;
}

export interface ListView<T> {
  root: HTMLDivElement;
  setRows(rows: T[]): void;
  selected(): T | null;
  focus(): void;
}

/** A report-mode list view: header, single selection, keyboard navigation. */
export function listView<T>(
  columns: { label: string; width?: string; cell: (row: T) => string }[],
  onActivate: (row: T) => void,
  onSelect: () => void = () => {},
): ListView<T> {
  const root = el("div", "w98-listview");
  root.tabIndex = 0;
  root.setAttribute("role", "listbox");
  const table = el("table");
  const colgroup = el("colgroup");
  const head = el("tr");
  for (const c of columns) {
    const col = el("col");
    if (c.width) col.style.width = c.width;
    colgroup.append(col);
    head.append(el("th", undefined, c.label));
  }
  const thead = el("thead");
  thead.append(head);
  const tbody = el("tbody");
  table.append(colgroup, thead, tbody);
  root.append(table);

  let rows: T[] = [];
  let index = -1;
  const select = (i: number) => {
    if (!rows.length) return;
    index = Math.max(0, Math.min(rows.length - 1, i));
    Array.from(tbody.children).forEach((tr, k) => {
      tr.classList.toggle("w98-selected", k === index);
      tr.setAttribute("aria-selected", String(k === index));
    });
    (tbody.children[index] as HTMLElement | undefined)?.scrollIntoView({ block: "nearest" });
    onSelect();
  };

  tbody.addEventListener("pointerdown", (e) => {
    const tr = (e.target as HTMLElement).closest("tr");
    if (tr) select(Array.prototype.indexOf.call(tbody.children, tr));
  });
  tbody.addEventListener("dblclick", (e) => {
    const tr = (e.target as HTMLElement).closest("tr");
    if (tr && rows[index]) onActivate(rows[index]);
  });
  root.addEventListener("keydown", (e) => {
    const page = Math.max(1, Math.floor(root.clientHeight / 16) - 2);
    const moves: Record<string, number> = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      PageDown: index + page,
      PageUp: index - page,
      Home: 0,
      End: rows.length - 1,
    };
    if (e.key in moves) {
      e.preventDefault();
      select(moves[e.key]);
    } else if (e.key === "Enter" && rows[index]) {
      e.preventDefault();
      onActivate(rows[index]);
    } else if (e.key.length === 1 && /\S/.test(e.key)) {
      // Type-ahead: jump to the next row starting with the letter.
      const key = e.key.toLowerCase();
      for (let k = 1; k <= rows.length; k++) {
        const j = (index + k) % rows.length;
        if (columns[0].cell(rows[j]).toLowerCase().startsWith(key)) {
          select(j);
          break;
        }
      }
    }
  });

  return {
    root,
    setRows(next) {
      rows = next;
      index = -1;
      tbody.replaceChildren(
        ...rows.map((r) => {
          const tr = el("tr");
          tr.setAttribute("role", "option");
          for (const c of columns) {
            const text = c.cell(r);
            const td = el("td", undefined, text);
            td.title = text;
            tr.append(td);
          }
          return tr;
        }),
      );
      if (rows.length) select(0);
    },
    selected: () => rows[index] ?? null,
    focus: () => root.focus(),
  };
}
