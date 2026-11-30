// Theme loading.
//
// The theme schema is the old eDEX-UI one, unchanged, so all 21 shipped themes
// (plus whatever people wrote for the Electron app) keep working. The only new
// piece is that fonts are registered through the FontFace API from the copied
// woff2 files, exactly like the original did.

export interface Theme {
  colors: {
    r: number;
    g: number;
    b: number;
    black?: string;
    light_black?: string;
    grey?: string;
    red?: string;
    yellow?: string;
  };
  cssvars: {
    font_main: string;
    font_main_light: string;
  };
  terminal: {
    fontFamily: string;
    fontSize?: number;
    cursorStyle?: 'block' | 'underline' | 'bar';
    foreground?: string;
    background?: string;
    cursor?: string;
    cursorAccent?: string;
    selection?: string;
  };
  injectCSS?: string;
  globe?: {
    base?: string;
    marker?: string;
    pin?: string;
    satellite?: string;
  };
}

export interface TerminalTheme {
  fontFamily: string;
  fontSize: number;
  cursorStyle: 'block' | 'underline' | 'bar';
  theme: {
    foreground: string;
    background: string;
    cursor: string;
    cursorAccent: string;
    selectionBackground: string;
  };
  /** Layout variants encoded by the theme's `injectCSS`, mapped to our DOM. */
  layout: ThemeLayout;
  /** Dot / marker colours from the theme's `globe` section. */
  globe: GlobePalette;
}

/// The original themes change layout through `injectCSS`, not just colours:
/// `-notype` hides the keyboard, some make the file manager full width, the
/// `disrupted` pair shifts the shell, `typeleft` moves panels around. Their CSS
/// targets the Electron DOM, so it is translated into classes on <body> instead
/// of being pasted verbatim (the raw text is still injected for anything that
/// happens to match).
export interface ThemeLayout {
  hideKeyboard: boolean;
  wideKeyboard: boolean;
  filesystemFull: boolean;
  filesystemHidden: boolean;
  disrupted: boolean;
  typeLeft: boolean;
  focusCompact: boolean;
  raw: string;
}

export interface GlobePalette {
  base: string;
  marker: string;
}

export const EMPTY_LAYOUT: ThemeLayout = {
  hideKeyboard: false,
  wideKeyboard: false,
  filesystemFull: false,
  filesystemHidden: false,
  disrupted: false,
  typeLeft: false,
  focusCompact: false,
  raw: '',
};

const LAYOUT_CLASSES = [
  'layout-hide-keyboard',
  'layout-wide-keyboard',
  'layout-fs-full',
  'layout-fs-hidden',
  'layout-disrupted',
  'layout-type-left',
  'layout-focus',
];

export function layoutOf(theme: Theme): ThemeLayout {
  const raw = theme.injectCSS ?? '';
  const has = (pattern: RegExp) => pattern.test(raw);
  return {
    // section#keyboard{display:none}
    hideKeyboard: has(/section#keyboard\s*\{[^}]*display\s*:\s*none/i),
    // section#keyboard{width:100vw} + a large spacebar
    wideKeyboard: has(/section#keyboard\s*\{[^}]*width\s*:\s*100vw/i),
    // section#filesystem{left:0;width:100vw}
    filesystemFull: has(/section#filesystem\s*\{[^}]*width\s*:\s*100vw/i),
    filesystemHidden: has(/section#filesystem\s*\{[^}]*display\s*:\s*none/i),
    // section#main_shell{position:relative;left:29vh}
    disrupted: has(/section#main_shell\s*\{[^}]*left\s*:\s*29vh/i),
    // section#filesystem{left:55vw}
    typeLeft: has(/section#filesystem\s*\{[^}]*left\s*:\s*55vw/i),
    // cyborg-focus: keyboard shrunk to a corner widget
    focusCompact: has(/section#keyboard\s*\{[^}]*bottom\s*:\s*3%/i),
    raw,
  };
}

function applyLayout(layout: ThemeLayout): void {
  document.body.classList.remove(...LAYOUT_CLASSES);
  if (layout.hideKeyboard) document.body.classList.add('layout-hide-keyboard');
  if (layout.wideKeyboard) document.body.classList.add('layout-wide-keyboard');
  if (layout.filesystemFull) document.body.classList.add('layout-fs-full');
  if (layout.filesystemHidden) document.body.classList.add('layout-fs-hidden');
  if (layout.disrupted) document.body.classList.add('layout-disrupted');
  if (layout.typeLeft) document.body.classList.add('layout-type-left');
  if (layout.focusCompact) document.body.classList.add('layout-focus');

  // Keep the raw CSS too: a future alias could match, and it documents intent.
  let style = document.querySelector<HTMLStyleElement>('style.theming');
  if (!style) {
    style = document.createElement('style');
    style.className = 'theming';
    document.head.append(style);
  }
  style.textContent = layout.raw;
}

const THEME_DIR = 'assets/themes';
const FONT_DIR = 'assets/fonts';

/** Font files are named after the family: "United Sans Medium" -> united_sans_medium.woff2 */
function fontFile(family: string): string {
  return `${FONT_DIR}/${family.toLowerCase().replace(/ /g, '_')}.woff2`;
}

export async function loadTheme(id: string): Promise<Theme> {
  const response = await fetch(`${THEME_DIR}/${id}.json`);
  if (!response.ok) throw new Error(`theme "${id}" not found`);
  return (await response.json()) as Theme;
}

async function registerFonts(theme: Theme): Promise<void> {
  const families = [
    theme.cssvars.font_main,
    theme.cssvars.font_main_light,
    theme.terminal.fontFamily,
  ].filter(Boolean);

  await Promise.all(
    families.map(async (family) => {
      try {
        const face = new FontFace(family, `url("${fontFile(family)}")`);
        await face.load();
        document.fonts.add(face);
      } catch {
        // A theme may name a font we do not ship; the CSS fallback handles it.
        console.warn(`font "${family}" unavailable`);
      }
    }),
  );
}

/** Relative luminance of "#rrggbb", 0..1. */
function luminance(hex: string): number {
  const clean = hex.replace('#', '');
  if (clean.length !== 6) return 0;
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
}

/** Applies the theme to CSS custom properties and returns xterm options. */
export async function applyTheme(theme: Theme): Promise<TerminalTheme> {
  await registerFonts(theme);

  const root = document.documentElement.style;
  const background = theme.colors.light_black ?? '#05080d';
  root.setProperty('--font_main', `"${theme.cssvars.font_main}"`);
  root.setProperty('--font_main_light', `"${theme.cssvars.font_main_light}"`);
  root.setProperty('--font_mono', `"${theme.terminal.fontFamily}"`);
  root.setProperty('--color_r', String(theme.colors.r));
  root.setProperty('--color_g', String(theme.colors.g));
  root.setProperty('--color_b', String(theme.colors.b));
  root.setProperty('--color_black', theme.colors.black ?? '#000000');
  root.setProperty('--color_light_black', background);
  root.setProperty('--color_grey', theme.colors.grey ?? '#262828');

  // `interstellar` is the one shipped theme that is actually light; it needs
  // inverted panel tints or the translucent-black panels read as mud.
  document.body.classList.toggle('theme-light', luminance(background) > 0.6);

  const layout = layoutOf(theme);
  applyLayout(layout);

  return {
    fontFamily: `"${theme.terminal.fontFamily}", monospace`,
    fontSize: theme.terminal.fontSize ?? 15,
    cursorStyle: theme.terminal.cursorStyle ?? 'block',
    theme: {
      foreground: theme.terminal.foreground ?? `rgb(${theme.colors.r},${theme.colors.g},${theme.colors.b})`,
      background: theme.terminal.background ?? theme.colors.light_black ?? '#05080d',
      cursor: theme.terminal.cursor ?? `rgb(${theme.colors.r},${theme.colors.g},${theme.colors.b})`,
      cursorAccent: theme.terminal.cursorAccent ?? theme.colors.black ?? '#000000',
      selectionBackground: theme.terminal.selection ?? 'rgba(170,207,209,0.3)',
    },
    layout,
    globe: {
      base: theme.globe?.base ?? `rgb(${theme.colors.r},${theme.colors.g},${theme.colors.b})`,
      marker: theme.globe?.marker ?? theme.globe?.pin ?? `rgb(${theme.colors.r},${theme.colors.g},${theme.colors.b})`,
    },
  };
}
