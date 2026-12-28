// Crisp vector icons matching the Liquid Glass macOS/Windows desktop aesthetic
window.GlassIcons = {
  // Crisp 4-pane luminous brand mark for Muelle Top Menu Bar
  muelleBrand(size = 13) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor" xmlns="http://www.w3.org/2000/svg">
      <rect x="2.5" y="2.5" width="8.5" height="8.5" rx="1.8"/>
      <rect x="13" y="2.5" width="8.5" height="8.5" rx="1.8"/>
      <rect x="2.5" y="13" width="8.5" height="8.5" rx="1.8"/>
      <rect x="13" y="13" width="8.5" height="8.5" rx="1.8"/>
    </svg>`;
  },

  // Muelle frosted 4-pane Start/Launchpad icon (leftmost dock item matching reference)
  muelleLauncher() {
    return `<svg viewBox="0 0 64 64" width="100%" height="100%" fill="none" xmlns="http://www.w3.org/2000/svg">
      <defs>
        <linearGradient id="mlPane" x1="12" y1="8" x2="52" y2="56" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.98"/>
          <stop offset="100%" stop-color="#DBEAFE" stop-opacity="0.88"/>
        </linearGradient>
        <linearGradient id="mlBg" x1="8" y1="6" x2="56" y2="58" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.22"/>
          <stop offset="100%" stop-color="#0F172A" stop-opacity="0.45"/>
        </linearGradient>
      </defs>
      <rect x="5" y="5" width="54" height="54" rx="15" fill="url(#mlBg)" stroke="rgba(255,255,255,0.34)" stroke-width="1.4"/>
      <rect x="15" y="15" width="15" height="15" rx="3.2" fill="url(#mlPane)"/>
      <rect x="34" y="15" width="15" height="15" rx="3.2" fill="url(#mlPane)"/>
      <rect x="15" y="34" width="15" height="15" rx="3.2" fill="url(#mlPane)"/>
      <rect x="34" y="34" width="15" height="15" rx="3.2" fill="url(#mlPane)"/>
    </svg>`;
  },

  // Vibrant emerald-teal Downloads folder icon matching Muelle Dock reference
  downloadsFolder() {
    return `<svg viewBox="0 0 64 64" width="100%" height="100%" fill="none" xmlns="http://www.w3.org/2000/svg">
      <defs>
        <linearGradient id="dlBack" x1="8" y1="10" x2="56" y2="54" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#34D399"/>
          <stop offset="100%" stop-color="#059669"/>
        </linearGradient>
        <linearGradient id="dlFront" x1="8" y1="20" x2="56" y2="56" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#6EE7B7"/>
          <stop offset="45%" stop-color="#10B981"/>
          <stop offset="100%" stop-color="#047857"/>
        </linearGradient>
      </defs>
      <path d="M7 18C7 14.7 9.7 12 13 12H24.6C26.5 12 28.2 12.9 29.3 14.4L31.4 17.2C32 18 32.9 18.5 33.9 18.5H51C54.3 18.5 57 21.2 57 24.5V48C57 51.3 54.3 54 51 54H13C9.7 54 7 51.3 7 48V18Z" fill="url(#dlBack)"/>
      <rect x="7" y="21" width="50" height="33" rx="8" fill="url(#dlFront)" stroke="rgba(255,255,255,0.34)" stroke-width="1.2"/>
      <path d="M32 28V43M32 43L25.5 36.5M32 43L38.5 36.5" stroke="#ECFDF5" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>
      <line x1="25" y1="47" x2="39" y2="47" stroke="rgba(236,253,245,0.85)" stroke-width="2.4" stroke-linecap="round"/>
    </svg>`;
  },

  // Crisp bright white-glass Recycle Bin icon matching Muelle Dock reference
  muelleRecycleBin(isEmpty) {
    const paper = isEmpty
      ? ''
      : `<path d="M21 19L26.5 13.5L32.5 16.5L38.5 13.5L43 19H21Z" fill="rgba(255,255,255,0.95)"/>`;
    return `<svg viewBox="0 0 64 64" width="100%" height="100%" fill="none" xmlns="http://www.w3.org/2000/svg">
      <defs>
        <linearGradient id="mBinBody" x1="16" y1="18" x2="48" y2="54" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.96"/>
          <stop offset="60%" stop-color="#E2E8F0" stop-opacity="0.90"/>
          <stop offset="100%" stop-color="#CBD5E1" stop-opacity="0.86"/>
        </linearGradient>
      </defs>
      ${paper}
      <path d="M17.5 21H46.5L43.2 49.5C42.9 52.2 40.6 54.2 37.9 54.2H26.1C23.4 54.2 21.1 52.2 20.8 49.5L17.5 21Z" fill="url(#mBinBody)" stroke="rgba(255,255,255,0.72)" stroke-width="1.4"/>
      <rect x="14.5" y="15.5" width="35" height="5.5" rx="2.75" fill="#F8FAFC"/>
      <path d="M26 15.5V13C26 11.3 27.3 10 29 10H35C36.7 10 38 11.3 38 13V15.5" stroke="#E2E8F0" stroke-width="2.4" stroke-linecap="round"/>
      <path d="M32 30L35.2 35.5H28.8L32 30Z" stroke="#475569" stroke-width="1.8" stroke-linejoin="round" opacity="0.62"/>
      <line x1="26" y1="27" x2="27" y2="47" stroke="rgba(100,116,139,0.34)" stroke-width="2" stroke-linecap="round"/>
      <line x1="38" y1="27" x2="37" y2="47" stroke="rgba(100,116,139,0.34)" stroke-width="2" stroke-linecap="round"/>
    </svg>`;
  },

  // Signature emerald green Launchpad icon (leftmost dock item)
  launchpad() {
    return `<svg viewBox="0 0 64 64" width="100%" height="100%" fill="none" xmlns="http://www.w3.org/2000/svg">
      <defs>
        <linearGradient id="lpBg" x1="8" y1="4" x2="56" y2="60" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#4ADE80"/>
          <stop offset="55%" stop-color="#22C55E"/>
          <stop offset="100%" stop-color="#15803D"/>
        </linearGradient>
        <linearGradient id="lpShine" x1="32" y1="2" x2="32" y2="34" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.42"/>
          <stop offset="100%" stop-color="#FFFFFF" stop-opacity="0"/>
        </linearGradient>
      </defs>
      <rect x="4" y="4" width="56" height="56" rx="15" fill="url(#lpBg)"/>
      <rect x="4.75" y="4.75" width="54.5" height="54.5" rx="14.25" stroke="rgba(255,255,255,0.35)" stroke-width="1.5"/>
      <rect x="6" y="5" width="52" height="26" rx="12" fill="url(#lpShine)"/>
      <rect x="15" y="17" width="34" height="7" rx="3.5" fill="rgba(255,255,255,0.95)"/>
      <rect x="15" y="28.5" width="24" height="7" rx="3.5" fill="rgba(255,255,255,0.88)"/>
      <rect x="15" y="40" width="30" height="7" rx="3.5" fill="rgba(255,255,255,0.78)"/>
      <circle cx="45.5" cy="32" r="3.5" fill="rgba(255,255,255,0.92)"/>
    </svg>`;
  },

  // Glassmorphic Recycle Bin icon (empty or full state)
  recycleBin(isEmpty) {
    const paper = isEmpty
      ? ''
      : `<path d="M22 19L27 14L33 17L39 14L43 19H22Z" fill="rgba(226,232,240,0.92)"/>
         <rect x="24" y="22" width="16" height="10" rx="2" fill="rgba(203,213,225,0.45)"/>`;
    return `<svg viewBox="0 0 64 64" width="100%" height="100%" fill="none" xmlns="http://www.w3.org/2000/svg">
      <defs>
        <linearGradient id="binBody" x1="16" y1="16" x2="48" y2="56" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#94A3B8" stop-opacity="0.72"/>
          <stop offset="50%" stop-color="#64748B" stop-opacity="0.65"/>
          <stop offset="100%" stop-color="#334155" stop-opacity="0.82"/>
        </linearGradient>
        <linearGradient id="binTop" x1="14" y1="14" x2="50" y2="20" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#E2E8F0"/>
          <stop offset="100%" stop-color="#94A3B8"/>
        </linearGradient>
      </defs>
      <rect x="6" y="6" width="52" height="52" rx="14" fill="rgba(30,41,59,0.52)" stroke="rgba(255,255,255,0.22)" stroke-width="1.2"/>
      ${paper}
      <path d="M19 21H45L42.2 48.5C41.9 51 39.8 53 37.3 53H26.7C24.2 53 22.1 51 21.8 48.5L19 21Z" fill="url(#binBody)" stroke="rgba(255,255,255,0.42)" stroke-width="1.5"/>
      <rect x="16" y="16" width="32" height="5" rx="2.5" fill="url(#binTop)"/>
      <path d="M27 16V13.5C27 12.1 28.1 11 29.5 11H34.5C35.9 11 37 12.1 37 13.5V16" stroke="#CBD5E1" stroke-width="2" stroke-linecap="round"/>
      <line x1="27" y1="27" x2="28" y2="46" stroke="rgba(255,255,255,0.45)" stroke-width="2" stroke-linecap="round"/>
      <line x1="32" y1="27" x2="32" y2="46" stroke="rgba(255,255,255,0.45)" stroke-width="2" stroke-linecap="round"/>
      <line x1="37" y1="27" x2="36" y2="46" stroke="rgba(255,255,255,0.45)" stroke-width="2" stroke-linecap="round"/>
    </svg>`;
  },

  weather(kind, size = 20) {
    const s = `width="${size}" height="${size}" viewBox="0 0 24 24" fill="none"`;
    switch (kind) {
      case 'clear-day':
        return `<svg ${s}><circle cx="12" cy="12" r="4.5" fill="#FDE047"/><g stroke="#FDE047" stroke-width="1.8" stroke-linecap="round"><line x1="12" y1="2.5" x2="12" y2="5"/><line x1="12" y1="19" x2="12" y2="21.5"/><line x1="2.5" y1="12" x2="5" y2="12"/><line x1="19" y1="12" x2="21.5" y2="12"/><line x1="5.3" y1="5.3" x2="7.1" y2="7.1"/><line x1="16.9" y1="16.9" x2="18.7" y2="18.7"/><line x1="18.7" y1="5.3" x2="16.9" y2="7.1"/><line x1="7.1" y1="16.9" x2="5.3" y2="18.7"/></g></svg>`;
      case 'clear-night':
        return `<svg ${s}><path d="M19.5 14.5A7.5 7.5 0 0 1 9.5 4.5a7.5 7.5 0 1 0 10 10Z" fill="#E2E8F0"/></svg>`;
      case 'partly-cloudy-day':
        return `<svg ${s}><circle cx="9" cy="8.5" r="3.4" fill="#FDE047"/><path d="M7.5 19h9.8a3.7 3.7 0 0 0 .5-7.35A5.2 5.2 0 0 0 7.7 10.6 3.8 3.8 0 0 0 7.5 19Z" fill="rgba(241,245,249,0.95)"/></svg>`;
      case 'partly-cloudy-night':
        return `<svg ${s}><path d="M16.2 8.2A4 4 0 0 1 11.4 3.5a4 4 0 1 0 4.8 4.7Z" fill="#CBD5E1"/><path d="M6.8 19h10.2a3.6 3.6 0 0 0 .4-7.18A5 5 0 0 0 7.8 11 3.7 3.7 0 0 0 6.8 19Z" fill="rgba(241,245,249,0.92)"/></svg>`;
      case 'rain':
      case 'drizzle':
        return `<svg ${s}><path d="M6.5 15.5h10.8a3.5 3.5 0 0 0 .5-6.95A5 5 0 0 0 8 7.5a3.7 3.7 0 0 0-1.5 8Z" fill="rgba(226,232,240,0.94)"/><path d="M9 18l-1 3M13 18l-1 3M17 18l-1 3" stroke="#60A5FA" stroke-width="1.8" stroke-linecap="round"/></svg>`;
      case 'thunderstorm':
        return `<svg ${s}><path d="M6.5 15h10.8a3.5 3.5 0 0 0 .5-6.95A5 5 0 0 0 8 7a3.7 3.7 0 0 0-1.5 8Z" fill="rgba(203,213,225,0.94)"/><path d="M13 14.5l-2.5 4h2.4l-1.4 3.5 4-5h-2.5l1.2-2.5Z" fill="#FACC15"/></svg>`;
      case 'snow':
        return `<svg ${s}><path d="M6.5 15.5h10.8a3.5 3.5 0 0 0 .5-6.95A5 5 0 0 0 8 7.5a3.7 3.7 0 0 0-1.5 8Z" fill="rgba(241,245,249,0.95)"/><circle cx="9" cy="19.5" r="1.2" fill="#BAE6FD"/><circle cx="13" cy="20" r="1.2" fill="#BAE6FD"/><circle cx="17" cy="19" r="1.2" fill="#BAE6FD"/></svg>`;
      case 'fog':
        return `<svg ${s}><path d="M6.5 14h11a3.2 3.2 0 0 0 .4-6.35A4.7 4.7 0 0 0 8.5 7 3.5 3.5 0 0 0 6.5 14Z" fill="rgba(226,232,240,0.88)"/><line x1="5" y1="17.5" x2="19" y2="17.5" stroke="#CBD5E1" stroke-width="1.8" stroke-linecap="round"/><line x1="7" y1="20.5" x2="17" y2="20.5" stroke="#94A3B8" stroke-width="1.8" stroke-linecap="round"/></svg>`;
      default: // cloudy
        return `<svg ${s}><path d="M6.8 18.5h10.6a3.8 3.8 0 0 0 .5-7.55A5.4 5.4 0 0 0 7.6 9.9a4 4 0 0 0-.8 8.6Z" fill="rgba(241,245,249,0.94)"/></svg>`;
    }
  },

  volume(level, muted, size = 16) {
    const s = `width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"`;
    if (muted || level === 0) {
      return `<svg ${s}><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" fill="currentColor" stroke="none"/><line x1="22" y1="9" x2="16" y2="15"/><line x1="16" y1="9" x2="22" y2="15"/></svg>`;
    }
    if (level < 45) {
      return `<svg ${s}><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" fill="currentColor" stroke="none"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/></svg>`;
    }
    return `<svg ${s}><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" fill="currentColor" stroke="none"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/><path d="M19.07 4.93a10 10 0 0 1 0 14.14"/></svg>`;
  },

  audioDevice(type) {
    const s = `width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"`;
    switch (type) {
      case 'headphones':
        return `<svg ${s}><path d="M3 18v-6a9 9 0 0 1 18 0v6"/><path d="M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3Z"/><path d="M3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3Z"/></svg>`;
      case 'hdmi':
        return `<svg ${s}><rect x="2" y="4" width="20" height="13" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>`;
      case 'bluetooth':
        return `<svg ${s}><polyline points="6.5 6.5 17.5 17.5 12 23 12 1 17.5 6.5 6.5 17.5"/></svg>`;
      case 'enhancer':
        return `<svg ${s}><rect x="5" y="2" width="14" height="20" rx="2.5"/><circle cx="12" cy="14" r="3.5"/><circle cx="12" cy="7" r="1" fill="currentColor"/></svg>`;
      default:
        return `<svg ${s}><rect x="4" y="2" width="16" height="20" rx="2"/><circle cx="12" cy="14" r="4"/><line x1="12" y1="6" x2="12.01" y2="6"/></svg>`;
    }
  },

  wifi(connected = true, size = 18) {
    const op = connected ? '1' : '0.45';
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" opacity="${op}"><path d="M5 12.55a11 11 0 0 1 14.08 0"/><path d="M1.42 9a16 16 0 0 1 21.16 0"/><path d="M8.53 16.11a6 6 0 0 1 6.95 0"/><circle cx="12" cy="20" r="1.2" fill="currentColor" stroke="none"/></svg>`;
  },

  bluetooth(size = 18) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6.5 6.5 17.5 17.5 12 23 12 1 17.5 6.5 6.5 17.5"/></svg>`;
  },

  airplane(size = 18) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><path d="M21 16v-2l-8-5V3.5a1.5 1.5 0 0 0-3 0V9l-8 5v2l8-2.5V19l-2 1.5V22l3.5-1 3.5 1v-1.5L13 19v-5.5l8 2.5Z"/></svg>`;
  },

  batterySaver(size = 18) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><path d="M13 2 4.5 13.5H11L10 22l8.5-11.5H12L13 2Z"/></svg>`;
  },

  nightLight(size = 18) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><path d="M20.354 15.354A9 9 0 0 1 8.646 3.646 9.003 9.003 0 0 0 12 21a9.003 9.003 0 0 0 8.354-5.646Z"/></svg>`;
  },

  hotspot(size = 18) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="2" fill="currentColor"/><path d="M16.24 7.76a6 6 0 0 1 0 8.49m-8.48-.01a6 6 0 0 1 0-8.49m11.31-2.82a10 10 0 0 1 0 14.14m-14.14 0a10 10 0 0 1 0-14.14"/></svg>`;
  },

  sun(size = 16) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>`;
  },

  sliders(size = 15) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><line x1="4" y1="8" x2="20" y2="8"/><circle cx="9" cy="8" r="2.2" fill="currentColor"/><line x1="4" y1="16" x2="20" y2="16"/><circle cx="15" cy="16" r="2.2" fill="currentColor"/></svg>`;
  },

  bell(size = 15) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>`;
  },

  chevronUp(size = 14) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="18 15 12 9 6 15"/></svg>`;
  },

  chevronRight(size = 14) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>`;
  },

  chevronLeft(size = 14) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>`;
  },

  gear(size = 16) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z"/></svg>`;
  },

  power(size = 17) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M18.36 6.64a9 9 0 1 1-12.73 0"/><line x1="12" y1="2" x2="12" y2="12"/></svg>`;
  },

  prev(size = 14) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><path d="M6 6h2v12H6zm3.5 6 8.5 6V6z"/></svg>`;
  },

  next(size = 14) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><path d="M16 6h2v12h-2zM6 18l8.5-6L6 6z"/></svg>`;
  },

  play(size = 15) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><path d="M7 5v14l12-7z"/></svg>`;
  },

  pause(size = 15) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/></svg>`;
  },

  search(size = 15) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.65" y2="16.65"/></svg>`;
  },

  sort(size = 13) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"/></svg>`;
  },

  plus(size = 14) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>`;
  },

  musicFallback() {
    return `<svg viewBox="0 0 64 64" width="100%" height="100%" fill="none"><rect width="64" height="64" rx="12" fill="url(#mg)"/><defs><linearGradient id="mg" x1="0" y1="0" x2="64" y2="64"><stop stop-color="#334155"/><stop offset="1" stop-color="#0F172A"/></linearGradient></defs><path d="M26 42a4 4 0 1 1-4-4 4 4 0 0 1 4 4Zm16-3a4 4 0 1 1-4-4 4 4 0 0 1 4 4Z" fill="#94A3B8"/><path d="M26 42V22l16-3v20" stroke="#CBD5E1" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
  },

  batteryMini(percent, charging) {
    const fillW = Math.max(1, Math.round((Math.min(100, Math.max(0, percent)) / 100) * 13));
    const color = charging ? '#4ADE80' : percent <= 20 ? '#F87171' : '#E2E8F0';
    return `<svg width="20" height="13" viewBox="0 0 24 14" fill="none"><rect x="1" y="2" width="18" height="10" rx="2.5" stroke="rgba(255,255,255,0.72)" stroke-width="1.5"/><rect x="3.5" y="4.5" width="${fillW}" height="5" rx="1" fill="${color}"/><path d="M21 5v4" stroke="rgba(255,255,255,0.72)" stroke-width="2" stroke-linecap="round"/></svg>`;
  },
};
