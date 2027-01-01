/** Which system the window is on, and what that system cannot do yet. */
const agent = typeof navigator === "undefined" ? "" : navigator.userAgent;

export const isWindows = /Windows/.test(agent);
export const isMac = /Mac OS X|Macintosh/.test(agent);

/** Where the library is kept, for when it cannot be opened to ask. */
export const libraryFolder = isWindows
  ? "%APPDATA%\\com.abubunamay.kazorbit"
  : isMac
    ? "~/Library/Application Support/com.abubunamay.kazorbit"
    : "~/.local/share/com.abubunamay.kazorbit";

/** Backups and disk cleanup need filesystem guarantees not yet built for Windows. */
export const canBackUp = !isWindows;
export const canCleanUp = !isWindows;
