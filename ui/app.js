(() => {
  'use strict';

  const Icons = window.GlassIcons;
  const IS_NATIVE_SHELL = Boolean(window.__GLASSDOCK_NATIVE_SHELL__);
  if (IS_NATIVE_SHELL) {
    document.body.classList.add('native-shell-mode');
  }
  const screenHeight = window.dockScreenHeight || window.innerHeight;
  document.documentElement.style.setProperty('--screen-height', `${screenHeight}px`);
  // Keep hit tests and wallpaper coordinates relative to the monitor even
  // while WebView2 is resizing between the bottom strip and full screen.
  const screenY = y => y + screenHeight - window.innerHeight;
  const ACCENT_PRESETS = ['#4CC2FF', '#34D399', '#A78BFA', '#FB923C', '#F472B6', '#FACC15'];

  // =========================================================================
  // APPLICATION STATE
  // =========================================================================
  const state = {
    config: null,
    dockItems: [],
    installedApps: [],
    recycleBin: { count: 0, size_bytes: 0, is_empty: true },
    desktopState: { fullscreen_active: false, window_behind_dock: false, input_lang: 'ENG' },
    audio: { volume: 50, muted: false, devices: [], active_device_name: 'Speakers' },
    quick: {
      wifi: true, wifi_available: true, wifi_ssid: '',
      bluetooth: false, bluetooth_available: true,
      airplane: false, battery_saver: false,
      battery_percent: 100, battery_charging: true, has_battery: false,
      night_light: false, hotspot: false, brightness: 80,
    },
    media: {
      active: false, is_playing: false, title: '', artist: '', album: '',
      app_name: '', position_secs: 0, duration_secs: 0, thumbnail: null, session_count: 0,
    },
    mediaLastSyncTs: Date.now(),
    mediaSeeking: false,
    weather: null,
    calendar: null,
    calViewYear: new Date().getFullYear(),
    calViewMonth: new Date().getMonth() + 1,
    calSelectedKey: null,
    stats: { cpu_percent: 0, ram_percent: 0, ram_used_gb: 0, ram_total_gb: 0 },
    trayIcons: [],
    trayPinEditMode: false,
    imeState: null,
    notifications: [],
    activeFlyout: null, // 'calendar' | 'quick' | 'audio' | 'media' | 'weather' | 'tray' | 'ime' | 'notif' | null
    launchpadOpen: false,
    configsOpen: false,
    configsTab: 'appearance',
    promptOpen: false,
    lpCategory: 'all',
    lpQuery: '',
    lpPage: 0,
    lpCols: 9,
    lpRows: 5,
    cityResults: [],
    ramStats: null,
    wallVersion: 1,
    iconRev: 1,
    dockHovered: false,
    draggingPinId: null,
  };

  // =========================================================================
  // IPC BRIDGE
  // =========================================================================
  function send(cmd, payload = {}) {
    try {
      window.ipc.postMessage(JSON.stringify({ cmd, ...payload }));
    } catch (e) {
      console.error('IPC send failed', cmd, e);
    }
  }

  let expanded = false;
  let shrinkTimer = null;
  let lastPanelSig = '';
  function updateViewport() {
    const needsScreen = Boolean(
      state.launchpadOpen || state.configsOpen || state.promptOpen ||
      state.activeFlyout || document.getElementById('context-menu').classList.contains('open') ||
      document.getElementById('toast-pill').classList.contains('visible')
    );
    const panelFullscreen = Boolean(state.launchpadOpen || state.configsOpen || state.promptOpen);
    if (needsScreen) {
      clearTimeout(shrinkTimer);
      shrinkTimer = null;
      if (!expanded) {
        expanded = true;
        send('set_view_expanded', { expanded });
      }
      const sig = `1|${panelFullscreen ? 1 : 0}|${state.activeFlyout || ''}`;
      if (sig !== lastPanelSig) {
        lastPanelSig = sig;
        send('panel_state', {
          active: true,
          fullscreen: panelFullscreen,
          active_flyout: state.activeFlyout || null,
        });
      }
    } else if ((expanded || lastPanelSig.startsWith('1|')) && !shrinkTimer) {
      // Let exit transitions finish and coalesce rapid toggles into one resize/hide.
      shrinkTimer = setTimeout(() => {
        shrinkTimer = null;
        expanded = false;
        document.getElementById('context-menu-items').replaceChildren();
        send('set_view_expanded', { expanded });
        if (lastPanelSig !== '0|0|') {
          lastPanelSig = '0|0|';
          send('panel_state', { active: false, fullscreen: false, active_flyout: null });
        }
      }, IS_NATIVE_SHELL ? 180 : 400);
    }
  }

  let toastTimer = null;
  function showToast(msg) {
    const el = document.getElementById('toast-pill');
    el.textContent = msg;
    el.classList.add('visible');
    updateViewport();
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      el.classList.remove('visible');
      updateViewport();
    }, 2400);
    // Record recent GlassDock notification
    const now = new Date();
    const ts = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
    state.notifications.unshift({ msg, ts });
    if (state.notifications.length > 12) state.notifications.pop();
    if (state.activeFlyout === 'notif') renderNotifFlyout();
  }

  // =========================================================================
  // LIQUID GLASS BACKDROP ALIGNMENT & HIT-REGION REPORTING
  // =========================================================================
  function hexToRgbTuple(hex) {
    const clean = (hex || '#4CC2FF').replace('#', '');
    if (clean.length !== 6) return '76, 194, 255';
    const r = parseInt(clean.slice(0, 2), 16);
    const g = parseInt(clean.slice(2, 4), 16);
    const b = parseInt(clean.slice(4, 6), 16);
    return `${r}, ${g}, ${b}`;
  }

  let lastVisualLayoutKey = '';
  function applyConfigVisuals(forceSync = false) {
    if (!state.config) return;
    const d = state.config.dock;
    const root = document.documentElement;
    root.style.setProperty('--accent', d.accent_color || '#4CC2FF');
    root.style.setProperty('--accent-rgb', hexToRgbTuple(d.accent_color));
    root.style.setProperty('--glass-blur', `${d.blur_strength}px`);
    root.style.setProperty('--glass-opacity', `${d.glass_opacity}`);
    root.style.setProperty('--dock-icon-size', `${d.icon_size}px`);
    root.style.setProperty('--bottom-margin', `${d.bottom_margin}px`);
    root.style.setProperty('--taskbar-offset', d.hide_windows_taskbar ? '0px' : '44px');
    root.style.setProperty('--wall-url', `url("http://glassdock.localhost/wallpaper?v=${state.wallVersion}")`);
    root.style.setProperty('--wall-lp-url', `url("http://glassdock.localhost/wallpaper-lp?v=${state.wallVersion}")`);

    document.body.classList.remove('glass-mode-auto', 'glass-mode-wallpaper', 'glass-mode-dark');
    document.body.classList.add(`glass-mode-${d.glass_mode || 'auto'}`);

    document.body.classList.remove('font-style-macos', 'font-style-jakarta', 'font-style-segoe');
    document.body.classList.add(`font-style-${d.font_style || 'macos'}`);

    const isMuelle = (d.dock_style || 'muelle') === 'muelle';
    const prevMuelle = document.body.classList.contains('dock-style-muelle');
    document.body.classList.toggle('dock-style-muelle', isMuelle);
    if (prevMuelle !== isMuelle && state.dockItems.length > 0) {
      renderDock();
    }

    const hideDock = state.desktopState.fullscreen_active && !state.launchpadOpen && !state.configsOpen;
    document.body.classList.toggle('dock-hidden', hideDock);
    document.body.classList.toggle('glass-over-window', Boolean(state.desktopState.window_behind_dock));
    document.body.classList.toggle('has-visible-app', Boolean(state.desktopState.has_visible_app));

    // Embedded Muelle Weather Card vs Classic Left Pill visibility
    const showWeather = d.show_weather;
    const showMedia = d.show_media && state.media.active;
    const dwc = document.getElementById('dock-weather-card');
    if (dwc) dwc.classList.toggle('visible', isMuelle && showWeather);

    const leftPill = document.getElementById('left-pill');
    const wBtn = document.getElementById('btn-weather-chip');
    const mMini = document.getElementById('media-mini');
    const sep = document.getElementById('left-pill-sep');

    wBtn.style.display = showWeather ? 'flex' : 'none';
    mMini.classList.toggle('hidden', !showMedia);
    sep.style.display = (showWeather && showMedia) ? 'block' : 'none';
    leftPill.classList.toggle('hidden-pill', isMuelle || (!showWeather && !showMedia));

    const lblTb = document.getElementById('lbl-toggle-taskbar');
    if (lblTb) {
      lblTb.textContent = d.hide_windows_taskbar ? 'Show Windows Taskbar' : 'Hide Windows Taskbar';
    }

    const layoutKey = `${d.dock_style}|${d.icon_size}|${d.bottom_margin}|${d.hide_windows_taskbar}|${hideDock}|${showWeather}|${showMedia}`;
    if (forceSync || layoutKey !== lastVisualLayoutKey) {
      lastVisualLayoutKey = layoutKey;
      requestAnimationFrame(() => {
        syncAllGlassPositions();
        reportHitRects();
      });
    }
  }

  function syncGlassPosition(el) {
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return;
    el.style.setProperty('--gx', `${Math.round(rect.left)}px`);
    el.style.setProperty('--gy', `${Math.round(screenY(rect.top))}px`);
  }

  function syncAllGlassPositions() {
    // Only sync visible glass surfaces (skip closed flyouts/menus)
    syncGlassPosition(document.getElementById('top-menubar'));
    syncGlassPosition(document.getElementById('left-pill'));
    syncGlassPosition(document.getElementById('dock-bar-bg'));
    syncGlassPosition(document.getElementById('right-pill'));
    if (state.activeFlyout) {
      syncGlassPosition(document.getElementById(`flyout-${state.activeFlyout}`));
    }
    const ctx = document.getElementById('context-menu');
    if (ctx && ctx.classList.contains('open')) {
      syncGlassPosition(ctx);
    }
  }

  let lastHitSignature = '';
  function reportHitRects(force = false, restoreFocus = false) {
    updateViewport();
    const fullscreenInteractive = state.launchpadOpen || state.configsOpen || state.promptOpen;
    const rects = [];

    if (!fullscreenInteractive && !document.body.classList.contains('dock-hidden')) {
      // Win32 needs the resting bounds immediately, even if the slide is interrupted.
      const shell = document.getElementById('bottom-shell');
      const shellShiftY = shell.getBoundingClientRect().bottom - window.innerHeight;

      const addRect = (el, padTop, padX, padBottom) => {
        if (!el) return;
        const style = getComputedStyle(el);
        if (style.display === 'none' || style.visibility === 'hidden') return;
        const r = el.getBoundingClientRect();
        if (r.width <= 0 || r.height <= 0) return;
        const topY = screenY(r.top) - (shell.contains(el) ? shellShiftY : 0);
        rects.push({
          x: Math.max(0, Math.floor(r.left - padX)),
          y: Math.max(0, Math.floor(topY - padTop)),
          w: Math.ceil(r.width + padX * 2),
          h: Math.ceil(r.height + padTop + padBottom),
        });
      };

      if (!IS_NATIVE_SHELL) {
        const isMuelle = document.body.classList.contains('dock-style-muelle');
        if (isMuelle) {
          // Report left & right menu bar wings ONLY — leave center Notch zone click-through for Dynamic Island!
          addRect(document.getElementById('topbar-left'), 0, 8, 2);
        } else {
          addRect(document.getElementById('left-pill'), 2, 6, 6);
        }
        addRect(document.getElementById('dock-bar'), state.dockHovered ? 40 : 2, 10, 6);
        addRect(document.getElementById('right-pill'), isMuelle ? 0 : 2, 6, isMuelle ? 2 : 6);
      }

      if (state.activeFlyout) {
        addRect(document.getElementById(`flyout-${state.activeFlyout}`), 10, 10, 18);
      }
      const ctx = document.getElementById('context-menu');
      if (ctx.classList.contains('open')) {
        addRect(ctx, 10, 10, 10);
      }
    }

    const payload = {
      rects,
      fullscreen_interactive: fullscreenInteractive,
      has_open_flyout: Boolean(state.activeFlyout) || document.getElementById('context-menu').classList.contains('open'),
    };
    const sig = JSON.stringify(payload);
    if (force || sig !== lastHitSignature) {
      lastHitSignature = sig;
      send('update_hit_rects', { ...payload, restore_focus: restoreFocus });
    }
  }

  // =========================================================================
  // CLOCK & DATE (LIVE 1s TICK)
  // =========================================================================
  const SHORT_DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  let lastClockTime = '';
  let lastClockDate = '';
  function updateClock() {
    const now = new Date();
    const use24 = state.config ? state.config.dock.clock_24h : true;
    let h = now.getHours();
    const m = String(now.getMinutes()).padStart(2, '0');
    let timeText;
    if (use24) {
      timeText = `${String(h).padStart(2, '0')}:${m}`;
    } else {
      const ampm = h >= 12 ? 'PM' : 'AM';
      h = h % 12 || 12;
      timeText = `${h}:${m} ${ampm}`;
    }
    const dayName = SHORT_DAYS[now.getDay()];
    const dd = String(now.getDate()).padStart(2, '0');
    const mm = String(now.getMonth() + 1).padStart(2, '0');
    const yyyy = now.getFullYear();
    const dateText = `${dayName} ${dd}/${mm}/${yyyy}`;

    if (timeText !== lastClockTime) {
      lastClockTime = timeText;
      document.getElementById('clock-time').textContent = timeText;
    }
    if (dateText !== lastClockDate) {
      lastClockDate = dateText;
      document.getElementById('clock-date').textContent = dateText;
    }

    // Live interpolate media timeline smoothly while playing
    if (state.media.active && state.media.is_playing && !state.mediaSeeking && state.activeFlyout === 'media') {
      renderMediaProgressOnly();
    }
  }

  // =========================================================================
  // MACOS MAGNIFICATION FLOATING DOCK ENGINE (ZERO-THRASH SPRING PHYSICS)
  // =========================================================================
  let dockMouseX = null;
  let dockAnimFrame = null;
  let dockLastFrameTs = 0;
  let dockSlots = []; // { id, el, iconEl, itemRef, currentScale, label }

  function syncTopbarActiveApp() {
    const el = document.getElementById('topbar-active-app');
    if (!el) return;
    const activeItem = state.dockItems.find((it) => it.active);
    el.textContent = activeItem ? activeItem.name : 'Desktop';
  }

  function renderDock() {
    const track = document.getElementById('dock-items-track');
    track.innerHTML = '';
    dockSlots = [];

    const iconSize = state.config ? state.config.dock.icon_size : 38;
    const isMuelle = !state.config || (state.config.dock.dock_style || 'muelle') === 'muelle';

    // 1. Far-left Launchpad / Start icon
    const lpEl = createDockSlot({
      id: '__launchpad__',
      label: 'Launchpad',
      svgHtml: isMuelle ? Icons.muelleLauncher() : Icons.launchpad(),
      running: false,
      active: false,
      pinned: false,
      draggable: false,
      onClick: () => toggleLaunchpad(),
      onContextMenu: (e) => openLaunchpadIconContextMenu(e),
    });
    track.appendChild(lpEl.el);
    dockSlots.push(lpEl);

    // 2. Pinned + Running App icons (with subtle divider between pinned and unpinned running apps in Muelle style)
    let addedUnpinnedDivider = false;
    const hasPinned = state.dockItems.some((it) => it.pinned);
    for (const item of state.dockItems) {
      if (isMuelle && hasPinned && !item.pinned && !addedUnpinnedDivider) {
        const sepRun = document.createElement('div');
        sepRun.className = 'dock-divider';
        track.appendChild(sepRun);
        addedUnpinnedDivider = true;
      }
      const slot = createDockSlot({
        id: item.id,
        label: item.name,
        imgUrl: `http://glassdock.localhost/icon/${item.icon_key}.png?v=${state.iconRev}`,
        running: item.running,
        active: item.active,
        pinned: item.pinned,
        draggable: item.pinned,
        itemRef: item,
        onClick: (el, curSlot) => {
          const cur = curSlot.itemRef || item;
          closeAllFlyouts();
          if (cur.running && cur.hwnds && cur.hwnds.length > 0) {
            send('focus_window', {
              hwnd: cur.hwnds[0],
              hwnds: cur.hwnds,
              path: cur.path || '',
              args: cur.args || '',
              working_dir: cur.working_dir || '',
              aumid: cur.aumid || null,
            });
          } else {
            el.classList.remove('bouncing');
            void el.offsetWidth;
            el.classList.add('bouncing');
            send('launch_app', {
              id: cur.id,
              path: cur.path,
              args: cur.args || '',
              working_dir: cur.working_dir || '',
              aumid: cur.aumid || null,
              run_as_admin: false,
            });
          }
        },
        onContextMenu: (e, curSlot) => openDockItemContextMenu(e, curSlot.itemRef || item),
      });
      track.appendChild(slot.el);
      dockSlots.push(slot);
    }

    // 3. Divider + Utility Cluster (Muelle: Downloads Folder + Crisp White Recycle Bin)
    const showBin = !state.config || state.config.dock.show_recycle_bin;
    if (isMuelle || showBin) {
      const sep = document.createElement('div');
      sep.className = 'dock-divider';
      track.appendChild(sep);

      if (isMuelle) {
        const dlSlot = createDockSlot({
          id: '__downloads__',
          label: 'Downloads',
          svgHtml: Icons.downloadsFolder(),
          running: false,
          active: false,
          pinned: false,
          draggable: false,
          onClick: () => {
            closeAllFlyouts();
            send('open_downloads');
          },
        });
        track.appendChild(dlSlot.el);
        dockSlots.push(dlSlot);
      }

      if (showBin) {
        const rbLabel = state.recycleBin.is_empty
          ? 'Recycle Bin (Empty)'
          : `Recycle Bin (${state.recycleBin.count} items)`;
        const rbSlot = createDockSlot({
          id: '__recycle_bin__',
          label: rbLabel,
          svgHtml: isMuelle
            ? Icons.muelleRecycleBin(state.recycleBin.is_empty)
            : Icons.recycleBin(state.recycleBin.is_empty),
          running: false,
          active: false,
          pinned: false,
          draggable: false,
          onClick: () => {
            closeAllFlyouts();
            send('open_recycle_bin');
          },
          onContextMenu: (e) => openRecycleBinContextMenu(e),
        });
        track.appendChild(rbSlot.el);
        dockSlots.push(rbSlot);
      }
    }

    syncTopbarActiveApp();

    // Reset base widths
    for (const s of dockSlots) {
      s.el.style.width = `${iconSize}px`;
      s.currentScale = 1;
    }

    requestAnimationFrame(() => {
      syncGlassPosition(document.getElementById('dock-bar-bg'));
      reportHitRects();
    });
  }

  function updateDockItemsInPlace(newItems) {
    const byId = new Map(newItems.map((it) => [it.id, it]));
    for (const slot of dockSlots) {
      const item = byId.get(slot.id);
      if (!item) continue;
      slot.itemRef = item;
      slot.label = item.name;
      slot.el.classList.toggle('active-window', Boolean(item.active));
      let dot = slot.el.querySelector('.dock-running-dot');
      if (item.running && !dot) {
        dot = document.createElement('div');
        dot.className = 'dock-running-dot';
        slot.el.appendChild(dot);
      } else if (!item.running && dot) {
        dot.remove();
      }
    }
    syncTopbarActiveApp();
  }

  function updateRecycleBinInPlace() {
    const rbSlot = dockSlots.find((s) => s.id === '__recycle_bin__');
    if (!rbSlot) return;
    const isMuelle = !state.config || (state.config.dock.dock_style || 'muelle') === 'muelle';
    rbSlot.label = state.recycleBin.is_empty
      ? 'Recycle Bin (Empty)'
      : `Recycle Bin (${state.recycleBin.count} items)`;
    rbSlot.iconEl.innerHTML = isMuelle
      ? Icons.muelleRecycleBin(state.recycleBin.is_empty)
      : Icons.recycleBin(state.recycleBin.is_empty);
  }

  function createDockSlot(opts) {
    const el = document.createElement('div');
    el.className = 'dock-item';
    if (opts.active) el.classList.add('active-window');
    el.dataset.id = opts.id;

    const iconEl = document.createElement('div');
    iconEl.className = 'dock-item-icon';
    if (opts.svgHtml) {
      iconEl.innerHTML = opts.svgHtml;
    } else if (opts.imgUrl) {
      const img = document.createElement('img');
      img.src = opts.imgUrl;
      img.alt = opts.label;
      img.draggable = false;
      img.onerror = () => {
        img.style.display = 'none';
        iconEl.innerHTML = makeInitialBadge(opts.label);
      };
      iconEl.appendChild(img);
    }
    el.appendChild(iconEl);

    if (opts.running) {
      const dot = document.createElement('div');
      dot.className = 'dock-running-dot';
      el.appendChild(dot);
    }

    const slot = {
      id: opts.id,
      el,
      iconEl,
      itemRef: opts.itemRef || null,
      currentScale: 1,
      label: opts.label,
    };

    el.addEventListener('click', (e) => {
      e.stopPropagation();
      opts.onClick(el, slot);
    });

    el.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      e.stopPropagation();
      opts.onContextMenu(e, slot);
    });

    // Drag & Drop Reorder for pinned icons
    if (opts.draggable) {
      el.draggable = true;
      el.addEventListener('dragstart', (e) => {
        state.draggingPinId = opts.id;
        el.classList.add('dragging');
        dockMouseX = null;
        hideDockTooltip();
        e.dataTransfer.effectAllowed = 'move';
        e.dataTransfer.setData('text/plain', opts.id);
      });
      el.addEventListener('dragend', () => {
        state.draggingPinId = null;
        el.classList.remove('dragging');
        document.querySelectorAll('.dock-item.drag-over').forEach((n) => n.classList.remove('drag-over'));
      });
      el.addEventListener('dragover', (e) => {
        if (!state.draggingPinId || state.draggingPinId === opts.id) return;
        e.preventDefault();
        el.classList.add('drag-over');
      });
      el.addEventListener('dragleave', () => {
        el.classList.remove('drag-over');
      });
      el.addEventListener('drop', (e) => {
        e.preventDefault();
        el.classList.remove('drag-over');
        if (!state.draggingPinId || state.draggingPinId === opts.id || !state.config) return;
        const ids = state.config.pinned_apps.map((p) => p.id);
        const fromIdx = ids.indexOf(state.draggingPinId);
        const toIdx = ids.indexOf(opts.id);
        if (fromIdx !== -1 && toIdx !== -1) {
          const [moved] = ids.splice(fromIdx, 1);
          ids.splice(toIdx, 0, moved);
          send('reorder_pins', { ids });
        }
      });
    }

    return slot;
  }

  function makeInitialBadge(name) {
    const ch = (name || '?').trim().charAt(0).toUpperCase() || 'A';
    return `<svg viewBox="0 0 64 64" width="100%" height="100%"><rect x="4" y="4" width="56" height="56" rx="14" fill="rgba(76,194,255,0.28)" stroke="rgba(255,255,255,0.3)" stroke-width="1.5"/><text x="32" y="41" text-anchor="middle" fill="#fff" font-size="26" font-weight="600" font-family="Segoe UI, sans-serif">${escapeHtml(ch)}</text></svg>`;
  }

  function hideDockTooltip() {
    document.getElementById('dock-tooltip').classList.remove('visible');
  }

  function startDockAnimationLoop() {
    if (dockAnimFrame) return;
    const dockBar = document.getElementById('dock-bar');
    const dockBg = document.getElementById('dock-bar-bg');
    const dockWrapper = document.getElementById('dock-wrapper');
    const tooltip = document.getElementById('dock-tooltip');
    dockBar.classList.add('animating');
    dockLastFrameTs = performance.now();

    const step = (now) => {
      const dt = Math.min(0.05, Math.max(0.004, (now - dockLastFrameTs) / 1000));
      dockLastFrameTs = now;
      const alpha = 1 - Math.exp(-dt * 20);

      const iconSize = state.config ? state.config.dock.icon_size : 32;
      const maxMag = state.config ? state.config.dock.magnification : 1.58;
      const influenceRadius = iconSize * 2.55;
      let needsAnotherFrame = false;
      let hoveredSlot = null;
      let minDist = Infinity;

      // PASS 1: Batch ALL DOM layout reads BEFORE any style writes (zero layout thrashing!)
      const barRect = dockBar.getBoundingClientRect();
      const wrapperW = dockWrapper.getBoundingClientRect().width;
      const centers = new Array(dockSlots.length);
      const activeHover = dockMouseX !== null && !state.draggingPinId;
      if (activeHover) {
        for (let i = 0; i < dockSlots.length; i++) {
          const r = dockSlots[i].el.getBoundingClientRect();
          centers[i] = r.left + r.width * 0.5;
        }
      }

      // PASS 2: Compute spring physics & write styles in one clean batch
      let anyScaleChanged = false;
      for (let i = 0; i < dockSlots.length; i++) {
        const slot = dockSlots[i];
        let targetScale = 1.0;
        if (activeHover) {
          const centerX = centers[i];
          const dist = Math.abs(dockMouseX - centerX);
          if (dist < minDist) {
            minDist = dist;
            hoveredSlot = { slot, centerX };
          }
          if (maxMag > 1.01 && dist < influenceRadius) {
            const norm = dist / influenceRadius;
            const bell = 0.5 * (1 + Math.cos(Math.PI * norm));
            targetScale = 1 + (maxMag - 1) * bell;
          }
        }

        const prevScale = slot.currentScale;
        const diff = targetScale - prevScale;
        if (Math.abs(diff) > 0.002) {
          slot.currentScale = prevScale + diff * alpha;
          needsAnotherFrame = true;
        } else {
          slot.currentScale = targetScale;
        }

        if (Math.abs(slot.currentScale - prevScale) > 0.0004 || !needsAnotherFrame) {
          anyScaleChanged = true;
          const s = slot.currentScale;
          const extraW = (s - 1) * iconSize * 0.72;
          const liftY = -(s - 1) * iconSize * 0.34;
          slot.el.style.width = `${(iconSize + extraW).toFixed(2)}px`;
          slot.iconEl.style.transform = `translate3d(0, ${liftY.toFixed(2)}px, 0) scale(${s.toFixed(4)})`;
        }
      }

      // Position floating tooltip above closest hovered icon
      if (activeHover && hoveredSlot && minDist < iconSize * 0.9) {
        if (tooltip.textContent !== hoveredSlot.slot.label) {
          tooltip.textContent = hoveredSlot.slot.label;
        }
        const relX = hoveredSlot.centerX - barRect.left;
        const offsetLeft = (wrapperW - barRect.width) * 0.5 + relX;
        tooltip.style.left = `${offsetLeft.toFixed(1)}px`;
        const extraLift = Math.max(0, (hoveredSlot.slot.currentScale - 1) * iconSize * 1.15);
        tooltip.style.bottom = `${Math.round(iconSize + 24 + extraLift)}px`;
        tooltip.classList.add('visible');
      } else {
        tooltip.classList.remove('visible');
      }

      if (anyScaleChanged) {
        dockBg.style.setProperty('--gx', `${Math.round(barRect.left)}px`);
        dockBg.style.setProperty('--gy', `${Math.round(screenY(barRect.top))}px`);
      }

      // STOP RAF cleanly as soon as spring settles (0% CPU/GPU while cursor rests stationary!)
      if (needsAnotherFrame) {
        dockAnimFrame = requestAnimationFrame(step);
      } else {
        dockAnimFrame = null;
        dockBar.classList.remove('animating');
        syncGlassPosition(dockBg);
        reportHitRects();
      }
    };
    dockAnimFrame = requestAnimationFrame(step);
  }

  function setupDockMouseEvents() {
    const bar = document.getElementById('dock-bar');
    bar.addEventListener('mouseenter', (e) => {
      state.dockHovered = true;
      dockMouseX = e.clientX;
      reportHitRects();
      startDockAnimationLoop();
    });
    bar.addEventListener('mousemove', (e) => {
      state.dockHovered = true;
      dockMouseX = e.clientX;
      startDockAnimationLoop();
    });
    bar.addEventListener('mouseleave', () => {
      onDockMouseLeave();
    });
  }

  function onDockMouseLeave() {
    if (!state.dockHovered && dockMouseX === null) return;
    state.dockHovered = false;
    dockMouseX = null;
    hideDockTooltip();
    startDockAnimationLoop();
    reportHitRects();
  }

  // =========================================================================
  // FLYOUT MANAGER
  // =========================================================================
  function toggleFlyout(name) {
    hideContextMenu();
    if (state.activeFlyout === name) {
      closeAllFlyouts();
      return;
    }
    closeAllFlyouts(false);
    state.activeFlyout = name;
    updateViewport();
    const el = document.getElementById(`flyout-${name}`);
    if (el) {
      el.classList.add('open');
      syncGlassPosition(el);
    }
    updateFlyoutTriggers();

    if (name === 'calendar') {
      renderCalendar();
      const now = new Date();
      state.calViewYear = now.getFullYear();
      state.calViewMonth = now.getMonth() + 1;
      state.calSelectedKey = `${now.getFullYear()}-${now.getMonth() + 1}-${now.getDate()}`;
      send('get_calendar', { year: state.calViewYear, month: state.calViewMonth });
    } else if (name === 'weather') {
      renderWeather();
    } else if (name === 'audio') {
      renderAudio();
      send('refresh_flyout', { name: 'audio' });
    } else if (name === 'quick') {
      renderQuickSettings();
      send('refresh_flyout', { name: 'quick' });
    } else if (name === 'tray') {
      state.trayPinEditMode = false;
      renderTrayFlyout();
      send('refresh_flyout', { name: 'tray' });
    } else if (name === 'ime') {
      renderImeFlyout();
      send('refresh_flyout', { name: 'ime' });
    } else if (name === 'notif') {
      renderNotifFlyout();
    } else if (name === 'media') {
      renderMedia();
      send('refresh_flyout', { name: 'media' });
    } else if (name === 'audio' || name === 'quick') {
      send('refresh_flyout', { name });
    }

    requestAnimationFrame(() => {
      if (el) syncGlassPosition(el);
      reportHitRects(true);
    });
  }

  function closeAllFlyouts(shouldReport = true) {
    state.activeFlyout = null;
    document.querySelectorAll('.flyout.open').forEach((f) => f.classList.remove('open'));
    hideContextMenu();
    updateFlyoutTriggers();
    if (shouldReport) reportHitRects(true);
  }

  function updateFlyoutTriggers() {
    const map = {
      weather: 'btn-weather-chip',
      media: 'btn-media-mini',
      calendar: 'btn-clock',
      quick: 'btn-quick',
      audio: 'btn-audio',
      tray: 'btn-tray-overflow',
      ime: 'btn-input-lang',
      notif: 'btn-notif',
    };
    for (const [key, id] of Object.entries(map)) {
      const el = document.getElementById(id);
      if (el) el.classList.toggle('active', state.activeFlyout === key);
    }
  }

  // =========================================================================
  // RENDERERS FOR ALL 5+ FLYOUTS & WIDGETS
  // =========================================================================
  function renderWeather() {
    const w = state.weather;
    if (!w) return;
    const unitSym = `°${w.unit || 'C'}`;
    document.getElementById('weather-chip-icon').innerHTML = Icons.weather(w.icon, 18);
    document.getElementById('weather-chip-temp').textContent = `${w.temp}${unitSym}`;

    // Populate integrated Muelle sky-blue Weather Card inside the right end of the Dock
    const dwc = document.getElementById('dock-weather-card');
    if (dwc) {
      document.getElementById('dwc-city').textContent = w.city || 'Weather';
      document.getElementById('dwc-cond').textContent = w.condition || 'Clear';
      document.getElementById('dwc-temp').textContent = `${w.temp}°`;
      document.getElementById('dwc-icon').innerHTML = Icons.weather(w.icon, 24);
      dwc.classList.remove('weather-sky-clear-day', 'weather-sky-cloudy', 'weather-sky-rain', 'weather-sky-night');
      const iconKind = String(w.icon || 'clear-day');
      if (iconKind.includes('night')) {
        dwc.classList.add('weather-sky-night');
      } else if (iconKind.includes('rain') || iconKind.includes('drizzle') || iconKind.includes('thunder')) {
        dwc.classList.add('weather-sky-rain');
      } else if (iconKind.includes('cloud') || iconKind.includes('fog')) {
        dwc.classList.add('weather-sky-cloudy');
      } else {
        dwc.classList.add('weather-sky-clear-day');
      }
    }

    document.getElementById('weather-city').textContent = w.city;
    document.getElementById('btn-weather-refresh').innerHTML = Icons.weather(w.icon, 26);
    document.getElementById('weather-big-temp').textContent = `${w.temp}${unitSym}`;
    document.getElementById('weather-cond-text').textContent = w.condition;
    const isVi = state.config && state.config.dock.language === 'vi';
    const hiLbl = isVi ? 'C' : 'C'; // matches Vietnamese C:21°C T:17°C aesthetic in ref image
    const loLbl = isVi ? 'T' : 'T';
    document.getElementById('weather-hl-text').textContent = `${hiLbl}:${w.high}${unitSym} ${loLbl}:${w.low}${unitSym}`;

    const row = document.getElementById('weather-hourly-row');
    row.innerHTML = '';
    (w.hourly || []).forEach((h, i) => {
      const col = document.createElement('div');
      col.className = 'weather-hour-col' + (i === 0 ? ' now' : '');
      col.innerHTML = `
        <div class="weather-hour-lbl">${escapeHtml(h.label)}</div>
        <div>${Icons.weather(h.icon, 18)}</div>
        <div class="weather-hour-temp tabular">${h.temp}°C</div>
      `.replace('°C', unitSym);
      row.appendChild(col);
    });
    applyConfigVisuals();
  }

  function formatDuration(secs) {
    if (!isFinite(secs) || secs < 0) return '0:00';
    const total = Math.floor(secs);
    const h = Math.floor(total / 3600);
    const m = Math.floor((total % 3600) / 60);
    const s = total % 60;
    if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
    return `${m}:${String(s).padStart(2, '0')}`;
  }

  function getInterpolatedMediaPos() {
    const m = state.media;
    let pos = m.position_secs || 0;
    if (m.is_playing) {
      const elapsed = (Date.now() - state.mediaLastSyncTs) / 1000;
      pos += Math.max(0, elapsed);
    }
    if (m.duration_secs > 0) pos = Math.min(pos, m.duration_secs);
    return pos;
  }

  function renderMediaProgressOnly() {
    const m = state.media;
    const pos = getInterpolatedMediaPos();
    const dur = Math.max(0, m.duration_secs || 0);
    const range = document.getElementById('media-seek-range');
    if (dur <= 0.5) {
      range.disabled = true;
      range.max = 100;
      range.value = 100;
      range.style.setProperty('--pct', '100%');
      document.getElementById('media-time-cur').textContent = m.is_playing ? '● LIVE' : 'PAUSED';
      document.getElementById('media-time-dur').textContent = m.app_name || '';
      return;
    }
    range.disabled = false;
    const pct = Math.min(100, (pos / dur) * 100);
    range.max = Math.floor(dur);
    range.value = Math.floor(pos);
    range.style.setProperty('--pct', `${pct.toFixed(1)}%`);
    document.getElementById('media-time-cur').textContent = formatDuration(pos);
    document.getElementById('media-time-dur').textContent = formatDuration(dur);
  }

  let lastMediaThumb = '__unset__';
  let lastMediaPlaying = null;
  let lastMediaActive = null;
  function renderMedia() {
    const m = state.media;
    const thumbKey = m.thumbnail || '';
    if (thumbKey !== lastMediaThumb) {
      lastMediaThumb = thumbKey;
      const artHtml = m.thumbnail
        ? `<img src="${m.thumbnail}" alt="Album Art" />`
        : Icons.musicFallback();
      document.getElementById('media-mini-art').innerHTML = artHtml;
      document.getElementById('media-flyout-art').innerHTML = artHtml;
    }

    document.getElementById('media-mini-title').textContent = m.title || 'No Media';
    document.getElementById('media-mini-artist').textContent = m.artist || m.app_name || '';
    document.getElementById('media-flyout-app').textContent = m.app_name || 'Media';
    document.getElementById('media-flyout-title').textContent = m.title || 'Nothing Playing';
    document.getElementById('media-flyout-artist').textContent = m.artist || m.album || '';

    if (m.is_playing !== lastMediaPlaying) {
      lastMediaPlaying = m.is_playing;
      document.getElementById('btn-mini-play').innerHTML = m.is_playing ? Icons.pause(13) : Icons.play(13);
      document.getElementById('btn-media-play').innerHTML = m.is_playing ? Icons.pause(18) : Icons.play(18);
    }
    if (!state.mediaSeeking && state.activeFlyout === 'media') {
      renderMediaProgressOnly();
    }

    if (!m.active && state.activeFlyout === 'media') {
      closeAllFlyouts();
    }
    if (m.active !== lastMediaActive) {
      lastMediaActive = m.active;
      applyConfigVisuals(true);
    }
  }

  function setRangeFill(el, val) {
    el.value = val;
    el.style.setProperty('--pct', `${val}%`);
  }

  function renderAudio() {
    const a = state.audio;
    const trayBtn = document.getElementById('btn-audio');
    trayBtn.innerHTML = Icons.volume(a.volume, a.muted, 16);

    const muteBtn = document.getElementById('audio-mute-btn');
    muteBtn.innerHTML = Icons.volume(a.volume, a.muted, 17);
    const qsVolIcon = document.getElementById('qs-vol-icon');
    qsVolIcon.innerHTML = Icons.volume(a.volume, a.muted, 17);

    const dispVol = a.muted ? 0 : a.volume;
    setRangeFill(document.getElementById('audio-vol-range'), dispVol);
    setRangeFill(document.getElementById('qs-vol-range'), dispVol);
    document.getElementById('audio-vol-num').textContent = String(dispVol);

    const list = document.getElementById('audio-device-list');
    list.innerHTML = '';
    if (!a.devices || a.devices.length === 0) {
      list.innerHTML = `<div style="font-size:12px;color:var(--text-muted);padding:8px 4px">No audio output devices found</div>`;
    } else {
      for (const dev of a.devices) {
        const row = document.createElement('button');
        row.className = 'audio-device-row' + (dev.is_default ? ' active' : '');
        row.innerHTML = `
          <span class="dev-indicator"></span>
          <span style="display:flex;color:var(--text-secondary)">${Icons.audioDevice(dev.icon_type)}</span>
          <span class="audio-device-name" title="${escapeHtml(dev.name)}">${escapeHtml(dev.name)}</span>
        `;
        row.addEventListener('click', () => {
          send('set_audio_device', { id: dev.id });
          showToast(`Audio output: ${dev.name}`);
        });
        list.appendChild(row);
      }
    }
  }

  function renderQuickSettings() {
    const q = state.quick;
    const isVi = state.config && state.config.dock.language === 'vi';
    const tiles = [
      { key: 'wifi', label: q.wifi && q.wifi_ssid ? q.wifi_ssid : 'Wi-Fi', active: q.wifi, icon: Icons.wifi(q.wifi, 19), cmd: 'toggle_wifi' },
      { key: 'bluetooth', label: 'Bluetooth', active: q.bluetooth, icon: Icons.bluetooth(19), cmd: 'toggle_bluetooth' },
      { key: 'airplane', label: isVi ? 'Máy bay' : 'Airplane', active: q.airplane, icon: Icons.airplane(19), cmd: 'toggle_airplane' },
      { key: 'battery', label: isVi ? 'Tiết kiệm pin' : 'Battery saver', active: q.battery_saver, icon: Icons.batterySaver(19), cmd: 'toggle_battery_saver' },
      { key: 'night', label: isVi ? 'Ánh sáng đêm' : 'Night light', active: q.night_light, icon: Icons.nightLight(19), cmd: 'toggle_night_light' },
      { key: 'hotspot', label: 'Hotspot', active: q.hotspot, icon: Icons.hotspot(19), cmd: 'toggle_hotspot' },
    ];

    const grid = document.getElementById('qs-grid');
    grid.innerHTML = '';
    for (const t of tiles) {
      const btn = document.createElement('button');
      btn.className = 'qs-tile' + (t.active ? ' active' : '');
      btn.title = t.label;
      btn.innerHTML = `<div>${t.icon}</div><div class="qs-tile-label">${escapeHtml(t.label)}</div>`;
      btn.addEventListener('click', () => {
        send(t.cmd);
      });
      grid.appendChild(btn);
    }

    setRangeFill(document.getElementById('qs-bright-range'), q.brightness);

    // Update mini system status icons on bottom-right pill
    const statusWrap = document.getElementById('tray-status-icons');
    let html = `<span title="${q.wifi ? (q.wifi_ssid || 'Wi-Fi Connected') : 'Wi-Fi Off'}" style="display:flex;align-items:center">${Icons.wifi(q.wifi, 14)}</span>`;
    if (q.has_battery) {
      html += `<span title="Battery ${q.battery_percent}%${q.battery_charging ? ' (Charging)' : ''}" style="display:flex;align-items:center">${Icons.batteryMini(q.battery_percent, q.battery_charging)}</span>`;
    }
    statusWrap.innerHTML = html;
  }

  function renderCalendar() {
    const cal = state.calendar;
    if (!cal) return;
    const isVi = state.config && state.config.dock.language === 'vi';

    document.getElementById('cal-grid-title').textContent = `${cal.month_name} ${cal.year}`;
    const now = new Date();
    const isCurrentMonth = cal.year === now.getFullYear() && cal.month === now.getMonth() + 1;
    document.getElementById('btn-cal-today').style.display = isCurrentMonth ? 'none' : 'inline-flex';

    // Find selected cell or today
    let selectedCell = cal.cells.find(
      (c) => `${c.solar_year}-${c.solar_month}-${c.solar_day}` === state.calSelectedKey
    ) || cal.today;

    document.getElementById('cal-left-weekday').textContent = selectedCell.weekday_name;
    document.getElementById('cal-left-day').textContent = String(selectedCell.solar_day);
    document.getElementById('cal-left-monthyear').textContent = `${selectedCell.month_name} ${selectedCell.solar_year}`;
    const leapSuffix = selectedCell.is_leap ? (isVi ? ' (nhuận)' : ' (leap)') : '';
    document.getElementById('cal-left-lunar').textContent = isVi
      ? `Âm lịch ${selectedCell.lunar_day}/${selectedCell.lunar_month}${leapSuffix}`
      : `Lunar ${selectedCell.lunar_day}/${selectedCell.lunar_month}${leapSuffix}`;
    document.getElementById('cal-left-zodiac').textContent = isVi
      ? selectedCell.can_chi_vi
      : selectedCell.zodiac_en;

    const tetEl = document.getElementById('cal-left-tet');
    if (selectedCell.days_until_tet === 0) {
      tetEl.textContent = isVi ? 'Chúc Mừng Năm Mới!' : 'Happy Lunar New Year!';
    } else {
      tetEl.textContent = isVi
        ? `Còn ${selectedCell.days_until_tet} ngày đến Tết Nguyên Đán`
        : `${selectedCell.days_until_tet} days until Lunar New Year`;
    }

    const grid = document.getElementById('cal-grid');
    grid.innerHTML = '';
    for (const c of cal.cells) {
      const key = `${c.solar_year}-${c.solar_month}-${c.solar_day}`;
      const btn = document.createElement('button');
      btn.className = 'cal-cell';
      if (!c.is_current_month) btn.classList.add('other-month');
      if (c.is_sunday) btn.classList.add('sunday');
      if (c.is_lunar_special) btn.classList.add('lunar-special');
      if (c.is_today) btn.classList.add('today');
      else if (key === state.calSelectedKey) btn.classList.add('selected');

      btn.innerHTML = `
        <span class="solar-num tabular">${c.solar_day}</span>
        <span class="lunar-num tabular">${escapeHtml(c.lunar_label)}</span>
      `;
      btn.addEventListener('click', () => {
        state.calSelectedKey = key;
        renderCalendar();
      });
      grid.appendChild(btn);
    }
  }

  function sendTrayIconClick(item, button, closeFlyoutFirst) {
    if (closeFlyoutFirst) closeAllFlyouts();
    send('tray_click', {
      owner_hwnd: item.owner_hwnd,
      uid: item.uid,
      callback_msg: item.callback_msg,
      version: item.version,
      exe_name: item.exe_name || '',
      button,
    });
  }

  function renderPinnedTrayBar() {
    const host = document.getElementById('tray-pinned-icons');
    if (!host) return;
    const pinned = (state.trayIcons || []).filter((it) => it.pinned);
    host.innerHTML = '';
    for (const item of pinned) {
      const btn = document.createElement('button');
      btn.className = 'tray-app-btn';
      btn.title = item.tooltip || item.exe_name || 'Tray App';
      const img = document.createElement('img');
      img.src = `http://glassdock.localhost/tray-icon/${encodeURIComponent(item.icon_key)}.png`;
      img.alt = item.tooltip || item.exe_name || '';
      img.draggable = false;
      img.onerror = () => {
        img.style.display = 'none';
        btn.innerHTML = `<span style="font-size:11px;font-weight:700">${escapeHtml((item.tooltip || item.exe_name || '?').charAt(0).toUpperCase())}</span>`;
      };
      btn.appendChild(img);
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        sendTrayIconClick(item, 'left', false);
      });
      btn.addEventListener('dblclick', (e) => {
        e.stopPropagation();
        sendTrayIconClick(item, 'double', false);
      });
      btn.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        e.stopPropagation();
        sendTrayIconClick(item, 'right', true);
      });
      host.appendChild(btn);
    }
    requestAnimationFrame(() => {
      syncGlassPosition(document.getElementById('right-pill'));
      reportHitRects();
    });
  }

  function renderTrayFlyout() {
    document.getElementById('stat-cpu').textContent = `${state.stats.cpu_percent}%`;
    document.getElementById('stat-ram').textContent = `${state.stats.ram_percent}%`;
    document.getElementById('stat-ram-sub').textContent = `${state.stats.ram_used_gb} / ${state.stats.ram_total_gb} GB`;

    const pinBtn = document.getElementById('btn-tray-pin-mode');
    if (pinBtn) {
      pinBtn.classList.toggle('active', state.trayPinEditMode);
      pinBtn.textContent = state.trayPinEditMode ? 'Done pinning' : 'Pin to bar';
    }

    const grid = document.getElementById('tray-overflow-grid');
    if (!grid) return;
    grid.innerHTML = '';

    // In normal mode show overflow icons; in Pin mode show ALL tray icons so user can pin/unpin any app
    const all = state.trayIcons || [];
    const list = state.trayPinEditMode ? all : all.filter((it) => !it.pinned);

    if (list.length === 0) {
      grid.innerHTML = `<div class="tray-empty-note">${state.trayPinEditMode ? 'No background tray apps detected' : 'All active tray apps are pinned on the bar'}</div>`;
      return;
    }

    for (const item of list) {
      const tile = document.createElement('button');
      tile.className = 'tray-ov-tile' + (item.pinned ? ' pinned-tile' : '');
      tile.title = state.trayPinEditMode
        ? `${item.tooltip || item.exe_name} — Click to ${item.pinned ? 'unpin from' : 'pin to'} dock bar`
        : `${item.tooltip || item.exe_name} (Left-click: open · Right-click: menu)`;
      const img = document.createElement('img');
      img.src = `http://glassdock.localhost/tray-icon/${encodeURIComponent(item.icon_key)}.png`;
      img.alt = item.tooltip || item.exe_name || '';
      img.draggable = false;
      img.onerror = () => {
        img.style.display = 'none';
        tile.innerHTML = `<span style="font-size:13px;font-weight:700">${escapeHtml((item.tooltip || item.exe_name || '?').charAt(0).toUpperCase())}</span>`;
      };
      tile.appendChild(img);
      if (item.pinned) {
        const dot = document.createElement('span');
        dot.className = 'tray-pin-dot';
        tile.appendChild(dot);
      }

      tile.addEventListener('click', (e) => {
        e.stopPropagation();
        if (state.trayPinEditMode) {
          if (item.in_visible_tray && !state.config?.pinned_tray_apps?.includes(item.app_key)) {
            showToast('Pinned by Windows taskbar settings');
          } else {
            send('toggle_tray_pin', { app_key: item.app_key });
          }
          return;
        }
        sendTrayIconClick(item, 'left', true);
      });
      tile.addEventListener('dblclick', (e) => {
        e.stopPropagation();
        if (!state.trayPinEditMode) sendTrayIconClick(item, 'double', true);
      });
      tile.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        e.stopPropagation();
        sendTrayIconClick(item, 'right', true);
      });
      grid.appendChild(tile);
    }
  }

  const JPN_IME_MODES = [
    { id: 'hiragana', badge: 'あ', title: 'Hiragana', sub: 'ひらがな (Alt + `)' },
    { id: 'katakana_full', badge: 'ア', title: 'Full-width Katakana', sub: '全角カタカナ' },
    { id: 'alpha_full', badge: 'Ａ', title: 'Full-width Alphanumeric', sub: '全角英数' },
    { id: 'katakana_half', badge: 'ｱ', title: 'Half-width Katakana', sub: '半角カタカナ' },
    { id: 'alpha_half', badge: 'A', title: 'Half-width Alphanumeric', sub: '半角英数 / Direct Input' },
  ];

  function renderImePill() {
    const im = state.imeState;
    const langBtn = document.getElementById('btn-input-lang');
    const modeBtn = document.getElementById('btn-ime-mode');
    if (!langBtn || !modeBtn) return;

    if (!im) {
      langBtn.textContent = state.desktopState.input_lang || 'ENG';
      modeBtn.classList.add('hidden');
      return;
    }

    langBtn.textContent = im.lang_code || 'ENG';
    if (im.is_japanese || im.is_ime_lang) {
      modeBtn.classList.remove('hidden');
      modeBtn.textContent = im.mode_badge || (im.ime_open ? 'あ' : 'A');
      modeBtn.classList.toggle('ime-active', Boolean(im.ime_open));
      modeBtn.title = `${im.mode_label} — Click: toggle あ/A · Right-click: all modes`;
    } else {
      modeBtn.classList.add('hidden');
    }

    requestAnimationFrame(() => {
      syncGlassPosition(document.getElementById('right-pill'));
      reportHitRects();
    });
  }

  function renderImeFlyout() {
    const im = state.imeState;
    const modesSection = document.getElementById('ime-modes-section');
    const modeList = document.getElementById('ime-mode-list');
    const langList = document.getElementById('ime-lang-list');
    if (!modesSection || !modeList || !langList) return;

    const hasJapanese = Boolean(im && (im.is_japanese || (im.languages || []).some((l) => l.is_japanese)));
    modesSection.style.display = hasJapanese ? 'block' : 'none';

    modeList.innerHTML = '';
    if (hasJapanese) {
      const curMode = im && im.is_japanese ? im.mode_id : '';
      for (const m of JPN_IME_MODES) {
        const active = curMode === m.id;
        const btn = document.createElement('button');
        btn.className = 'ime-option-row' + (active ? ' active' : '');
        btn.innerHTML = `
          <span class="ime-badge-box">${escapeHtml(m.badge)}</span>
          <span class="ime-option-meta">
            <span class="ime-option-title">${escapeHtml(m.title)}</span>
            <span class="ime-option-sub">${escapeHtml(m.sub)}</span>
          </span>
          ${active ? '<span class="ime-option-check">✓</span>' : ''}
        `;
        btn.addEventListener('click', (e) => {
          e.stopPropagation();
          closeAllFlyouts();
          send('set_ime_mode', { mode: m.id });
        });
        modeList.appendChild(btn);
      }
    }

    langList.innerHTML = '';
    const langs = (im && im.languages) ? im.languages : [];
    for (const l of langs) {
      const btn = document.createElement('button');
      btn.className = 'ime-option-row' + (l.active ? ' active' : '');
      btn.innerHTML = `
        <span class="ime-badge-box" style="font-size:11px;letter-spacing:0.3px">${escapeHtml(l.code)}</span>
        <span class="ime-option-meta">
          <span class="ime-option-title">${escapeHtml(l.name)}</span>
          <span class="ime-option-sub">${l.is_japanese ? 'Microsoft IME (Hiragana / Katakana)' : 'Keyboard Layout'}</span>
        </span>
        ${l.active ? '<span class="ime-option-check">✓</span>' : ''}
      `;
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        closeAllFlyouts();
        send('set_input_lang', { hkl: l.hkl });
      });
      langList.appendChild(btn);
    }
  }

  function renderNotifFlyout() {
    const list = document.getElementById('notif-list');
    if (state.notifications.length === 0) {
      list.innerHTML = `<div style="font-size:12.5px;color:var(--text-muted);text-align:center;padding:24px 8px">No new notifications</div>`;
      return;
    }
    list.innerHTML = state.notifications
      .map(
        (n) => `<div style="padding:9px 11px;border-radius:12px;background:rgba(255,255,255,0.07);border:1px solid rgba(255,255,255,0.09);display:flex;justify-content:space-between;gap:8px;font-size:12px">
          <span>${escapeHtml(n.msg)}</span>
          <span class="tabular" style="color:var(--text-muted);flex-shrink:0">${escapeHtml(n.ts)}</span>
        </div>`
      )
      .join('');
  }

  // =========================================================================
  // CONTEXT MENUS (DOCK ITEMS, LAUNCHPAD APPS, RECYCLE BIN)
  // =========================================================================
  function showContextMenu(x, y, entries) {
    const menu = document.getElementById('context-menu');
    const container = document.getElementById('context-menu-items');
    container.innerHTML = '';

    for (const entry of entries) {
      if (entry.sep) {
        const div = document.createElement('div');
        div.className = 'ctx-sep';
        container.appendChild(div);
        continue;
      }
      const btn = document.createElement('button');
      btn.className = 'ctx-item' + (entry.danger ? ' danger' : '');
      btn.innerHTML = `<span>${escapeHtml(entry.label)}</span>${entry.hint ? `<span style="opacity:.55;font-size:11px">${escapeHtml(entry.hint)}</span>` : ''}`;
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        hideContextMenu();
        entry.action();
      });
      container.appendChild(btn);
    }

    menu.classList.add('open');
    // Keep strictly inside viewport
    const mw = menu.offsetWidth || 200;
    const mh = menu.offsetHeight || 160;
    const left = Math.min(window.innerWidth - mw - 10, Math.max(10, x));
    const bottom = Math.max(10, Math.min(screenHeight - mh - 10, window.innerHeight - y));
    menu.style.left = `${left}px`;
    menu.style.bottom = `${bottom}px`;

    syncGlassPosition(menu);
    reportHitRects(true);
  }

  function hideContextMenu() {
    const menu = document.getElementById('context-menu');
    if (menu.classList.contains('open')) {
      menu.classList.remove('open');
      reportHitRects(true);
    }
  }

  function openLaunchpadIconContextMenu(e) {
    showContextMenu(e.clientX, e.clientY, [
      { label: 'Open Launchpad', action: () => toggleLaunchpad(true) },
      { label: 'Add Custom App...', action: () => send('add_custom_app') },
      { label: 'GlassDock Configs', action: () => openConfigs() },
      { sep: true },
      { label: 'Rescan Installed Apps', action: () => { send('rescan_apps'); showToast('Scanning installed apps...'); } },
    ]);
  }

  function openRecycleBinContextMenu(e) {
    const items = [
      { label: 'Open Recycle Bin', action: () => send('open_recycle_bin') },
    ];
    if (!state.recycleBin.is_empty) {
      items.push({ sep: true });
      items.push({
        label: `Empty Recycle Bin (${state.recycleBin.count})`,
        danger: true,
        action: () => send('empty_recycle_bin'),
      });
    }
    showContextMenu(e.clientX, e.clientY, items);
  }

  function openDockItemContextMenu(e, item) {
    const items = [
      {
        label: item.running ? 'Open New Window' : 'Open',
        action: () => send('launch_app', {
          id: item.id, path: item.path, args: item.args || '',
          working_dir: item.working_dir || '', aumid: item.aumid || null, run_as_admin: false,
        }),
      },
    ];
    if (item.path) {
      items.push({
        label: 'Run as Administrator',
        action: () => send('launch_app', {
          id: item.id, path: item.path, args: item.args || '',
          working_dir: item.working_dir || '', aumid: null, run_as_admin: true,
        }),
      });
    }
    items.push({ sep: true });
    if (item.pinned) {
      items.push({
        label: 'Unpin from Dock',
        action: () => send('unpin_app', { id: item.id }),
      });
    } else {
      items.push({
        label: 'Pin to Dock',
        action: () => send('pin_app', {
          app: {
            id: item.id, name: item.name, path: item.path, args: item.args || '',
            working_dir: item.working_dir || '', icon_key: item.icon_key, aumid: item.aumid || null,
          },
        }),
      });
    }
    if (item.running && item.hwnds && item.hwnds.length > 0) {
      items.push({ sep: true });
      if (item.hwnds.length > 1) {
        items.push({
          label: 'Close Window',
          danger: true,
          action: () => send('close_window', { hwnds: [item.hwnds[0]] }),
        });
        items.push({
          label: `Close All Windows (${item.hwnds.length})`,
          danger: true,
          action: () => send('close_window', { hwnds: item.hwnds }),
        });
      } else {
        items.push({
          label: 'Close Window',
          danger: true,
          action: () => send('close_window', { hwnds: item.hwnds }),
        });
      }
      if (!/explorer\.exe$/i.test(item.path || '')) {
        items.push({
          label: 'Force Quit',
          danger: true,
          action: () => send('force_quit_window', { hwnds: item.hwnds }),
        });
      }
    }
    showContextMenu(e.clientX, e.clientY, items);
  }

  function openLaunchpadAppContextMenu(e, app) {
    const isPinned = state.config && state.config.pinned_apps.some((p) => p.id === app.id);
    const items = [
      {
        label: 'Open',
        action: () => launchFromLaunchpad(app, false),
      },
    ];
    if (app.path) {
      items.push({
        label: 'Run as Administrator',
        action: () => launchFromLaunchpad(app, true),
      });
    }
    items.push({
      label: isPinned ? 'Unpin from Dock' : 'Pin to Dock',
      action: () => {
        if (isPinned) {
          send('unpin_app', { id: app.id });
          showToast(`Unpinned ${app.name}`);
        } else {
          send('pin_app', {
            app: {
              id: app.id, name: app.name, path: app.path, args: app.args || '',
              working_dir: app.working_dir || '', icon_key: app.icon_key, aumid: app.aumid || null,
            },
          });
          showToast(`Pinned ${app.name} to Dock`);
        }
      },
    });
    items.push({ sep: true });
    const cats = (state.config ? state.config.categories : []).filter((c) => c.id !== 'all');
    for (const c of cats) {
      items.push({
        label: `Move to ${c.name}`,
        hint: app.category === c.id ? '✓' : '',
        action: () => send('set_app_category', { app_id: app.id, category_id: c.id }),
      });
    }
    items.push({ sep: true });
    items.push({
      label: 'Hide from Launchpad',
      danger: true,
      action: () => send('hide_app', { id: app.id }),
    });
    showContextMenu(e.clientX, e.clientY, items);
  }

  // =========================================================================
  // FULLSCREEN LAUNCHPAD (Ref Image 2)
  // =========================================================================
  function computeLaunchpadGridDims() {
    const w = window.innerWidth;
    const h = screenHeight;
    state.lpCols = w >= 1320 ? 9 : w >= 1024 ? 7 : 6;
    state.lpRows = h >= 920 ? 6 : h >= 760 ? 5 : 4;
    document.getElementById('lp-grid').style.setProperty('--lp-cols', String(state.lpCols));
  }

  let launchpadFocusTimer;
  let launchpadCleanupTimer;
  let launchpadFreeAppsTimer;
  function toggleLaunchpad(forceState, { restoreFocus = true } = {}) {
    const next = typeof forceState === 'boolean' ? forceState : !state.launchpadOpen;
    if (next === state.launchpadOpen) return;
    clearTimeout(launchpadFocusTimer);
    clearTimeout(launchpadCleanupTimer);
    clearTimeout(launchpadFreeAppsTimer);
    const input = document.getElementById('lp-search-input');
    closeAllFlyouts(false);
    document.getElementById('power-popover').classList.remove('open');
    document.getElementById('sort-popover').classList.remove('open');

    state.launchpadOpen = next;
    state.dockHovered = false;
    dockMouseX = null;
    hideDockTooltip();
    document.body.classList.toggle('launchpad-open', next);
    document.getElementById('launchpad-overlay').classList.toggle('open', next);
    // Coordinate with embedded Dynamic Island so Launchpad's Search bar is never overlapped
    send('set_launchpad_open', { open: next });

    if (next) {
      computeLaunchpadGridDims();
      state.lpPage = 0;
      if (state.installedApps.length === 0) {
        fetchInstalledApps();
      } else {
        renderLaunchpad();
      }
      // Force synchronous layout while hidden, wait briefly for pre-cached wallpaper/icons (max 45ms, never RAF-deadlocked!)
      const lpEl = document.getElementById('launchpad-overlay');
      void lpEl.offsetHeight;
      let revealed = false;
      const revealNow = () => {
        if (revealed || !state.launchpadOpen) return;
        revealed = true;
        reportHitRects(true, false);
        if (!state.configsOpen && !state.promptOpen) input.focus({ preventScroll: true });
      };
      const imgs = Array.from(document.querySelectorAll('#lp-grid img, #lp-categories img'));
      const waitIcons = imgs.length > 0
        ? Promise.all(imgs.map((im) => (im.complete ? Promise.resolve() : im.decode().catch(() => {}))))
        : Promise.resolve();
      const wallImg = new Image();
      wallImg.src = `http://glassdock.localhost/wallpaper-lp?v=${state.wallVersion}`;
      const waitWall = wallImg.complete ? Promise.resolve() : wallImg.decode().catch(() => {});
      Promise.race([
        Promise.all([waitWall, waitIcons]),
        new Promise((res) => setTimeout(res, 55)),
      ]).then(revealNow);
      launchpadFocusTimer = setTimeout(revealNow, 65);
    } else {
      reportHitRects(true, restoreFocus);
      input.blur();
      state.lpQuery = '';
      input.value = '';
      document.getElementById('lp-search-clear').classList.remove('visible');
      if (!IS_NATIVE_SHELL) {
        startDockAnimationLoop();
      }
      launchpadCleanupTimer = setTimeout(() => {
        if (state.launchpadOpen) return;
        document.getElementById('lp-grid').replaceChildren();
        document.getElementById('lp-categories').replaceChildren();
        document.getElementById('lp-dots').replaceChildren();
        if (!IS_NATIVE_SHELL) syncAllGlassPositions();
        reportHitRects();
      }, 220);
    }
  }

  function getFilteredLaunchpadApps() {
    let list = [...state.installedApps];
    if (state.lpCategory !== 'all') {
      list = list.filter((a) => a.category === state.lpCategory);
    }
    const q = state.lpQuery.trim().toLowerCase();
    if (q) {
      list = list.filter((a) => a.name.toLowerCase().includes(q) || a.category.toLowerCase().includes(q));
    }
    const sortMode = state.config ? state.config.dock.launchpad_sort : 'name_asc';
    switch (sortMode) {
      case 'name_desc':
        list.sort((a, b) => b.name.toLowerCase().localeCompare(a.name.toLowerCase()));
        break;
      case 'most_used':
        list.sort((a, b) => (b.usage - a.usage) || a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
        break;
      case 'category':
        list.sort((a, b) => a.category.localeCompare(b.category) || a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
        break;
      default:
        list.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
    }
    return list;
  }

  function launchFromLaunchpad(app, runAsAdmin) {
    send('launch_app', {
      id: app.id,
      path: app.path,
      args: app.args || '',
      working_dir: app.working_dir || '',
      aumid: app.aumid || null,
      run_as_admin: runAsAdmin,
    });
    toggleLaunchpad(false, { restoreFocus: false });
  }

  function catHexToRgb(hex) {
    const clean = (hex || '#94A3B8').replace('#', '').trim();
    const full = clean.length === 3 ? clean.split('').map((c) => c + c).join('') : clean;
    const num = parseInt(full, 16);
    if (Number.isNaN(num)) return '148, 163, 184';
    return `${(num >> 16) & 255}, ${(num >> 8) & 255}, ${num & 255}`;
  }

  function pickCategoryPreviewApps(apps, catId) {
    const pinnedIds = new Set((state.config?.pinned_apps || []).map((p) => p.id));
    const preferred = [
      'antigravity', 'visual studio code', 'google chrome', 'microsoft edge', 'discord',
      'zalo', 'telegram', 'spotify', 'claude', 'chatgpt', 'vlc', 'photos', 'itunes',
      'xbox', 'nvidia', 'mumuplayer', 'game bar', 'calculator', 'settings', 'word',
      'excel', 'file explorer', 'winrar', 'foxit', 'arduino', 'android studio',
    ];
    const pool = catId === 'all' ? apps : apps.filter((a) => a.category === catId);
    const ranked = [...pool].sort((a, b) => {
      const aPin = pinnedIds.has(a.id) ? 1 : 0;
      const bPin = pinnedIds.has(b.id) ? 1 : 0;
      if (aPin !== bPin) return bPin - aPin;
      const al = a.name.toLowerCase();
      const bl = b.name.toLowerCase();
      const aIdx = preferred.findIndex((k) => al.includes(k));
      const bIdx = preferred.findIndex((k) => bl.includes(k));
      const aScore = aIdx === -1 ? 999 : aIdx;
      const bScore = bIdx === -1 ? 999 : bIdx;
      if (aScore !== bScore) return aScore - bScore;
      return (b.usage - a.usage) || al.localeCompare(bl);
    });
    const unique = [];
    const seenKeys = new Set();
    const seenBrands = new Set();
    for (const app of ranked) {
      if (unique.length >= 4) break;
      const dedupKey = app.icon_key || app.name.toLowerCase();
      const brand = (app.name || '').trim().toLowerCase().split(/[\s\-_]+/)[0];
      if (seenKeys.has(dedupKey) || (brand.length >= 3 && seenBrands.has(brand))) continue;
      seenKeys.add(dedupKey);
      if (brand.length >= 3) seenBrands.add(brand);
      unique.push(app);
    }
    return unique;
  }

  let lpCatPreviewCacheKey = '';
  let lpCatPreviewCache = new Map();

  function getCachedCategoryPreviewApps(apps, catId) {
    const key = `${apps.length}|${state.iconRev}|${(state.config?.pinned_apps || []).length}`;
    if (key !== lpCatPreviewCacheKey) {
      lpCatPreviewCacheKey = key;
      lpCatPreviewCache = new Map();
    }
    if (!lpCatPreviewCache.has(catId)) {
      lpCatPreviewCache.set(catId, pickCategoryPreviewApps(apps, catId));
    }
    return lpCatPreviewCache.get(catId);
  }

  function renderLaunchpad() {
    // Render Color-Tinted Liquid Glass Category Folder Cards with live 4-icon previews (cached + DocumentFragment)
    const catsWrap = document.getElementById('lp-categories');
    const catsFrag = document.createDocumentFragment();
    const categories = state.config ? state.config.categories : [];
    const counts = { all: state.installedApps.length };
    for (const a of state.installedApps) {
      counts[a.category] = (counts[a.category] || 0) + 1;
    }

    for (const cat of categories) {
      const btn = document.createElement('button');
      btn.className = 'cat-card' + (state.lpCategory === cat.id ? ' active' : '');
      btn.style.setProperty('--cat-rgb', catHexToRgb(cat.color));
      const count = counts[cat.id] || 0;
      const previews = getCachedCategoryPreviewApps(state.installedApps, cat.id);
      const previewHtml = previews
        .map(
          (p) =>
            `<img src="http://glassdock.localhost/icon/${p.icon_key}.png?v=${state.iconRev}" alt="" decoding="async" onerror="this.style.display='none'" />`
        )
        .join('');
      btn.innerHTML = `
        <div class="cat-card-head">
          <div class="cat-card-title">${escapeHtml(cat.name)}</div>
          <div class="cat-card-sub tabular">${count} ${count === 1 ? 'app' : 'apps'}</div>
        </div>
        <div class="cat-card-previews">${previewHtml}</div>
      `;
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        state.lpCategory = cat.id;
        state.lpPage = 0;
        renderLaunchpad();
      });
      if (!cat.builtin) {
        btn.addEventListener('contextmenu', (e) => {
          e.preventDefault();
          e.stopPropagation();
          showContextMenu(e.clientX, e.clientY, [
            {
              label: `Delete "${cat.name}"`,
              danger: true,
              action: () => {
                if (state.lpCategory === cat.id) state.lpCategory = 'all';
                send('delete_category', { id: cat.id });
              },
            },
          ]);
        });
      }
      catsFrag.appendChild(btn);
    }

    // Rightmost "+ New" category card matching reference layout
    const addBtn = document.createElement('button');
    addBtn.className = 'cat-new-card';
    addBtn.title = 'Add Category';
    addBtn.innerHTML = `<span class="cat-new-plus">${Icons.plus(14)}</span><span class="cat-new-label">New</span>`;
    addBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      openNewCategoryPrompt();
    });
    catsFrag.appendChild(addBtn);
    catsWrap.replaceChildren(catsFrag);

    // Filter & paginate app grid
    const filtered = getFilteredLaunchpadApps();
    const perPage = Math.max(12, state.lpCols * state.lpRows);
    const totalPages = Math.max(1, Math.ceil(filtered.length / perPage));
    if (state.lpPage >= totalPages) state.lpPage = totalPages - 1;
    if (state.lpPage < 0) state.lpPage = 0;

    const slice = filtered.slice(state.lpPage * perPage, (state.lpPage + 1) * perPage);
    const grid = document.getElementById('lp-grid');

    if (slice.length === 0) {
      grid.innerHTML = `<div class="lp-empty">No applications match "${escapeHtml(state.lpQuery || state.lpCategory)}"</div>`;
    } else {
      const gridFrag = document.createDocumentFragment();
      for (const app of slice) {
        const card = document.createElement('button');
        card.className = 'lp-app-card';
        card.title = app.name;
        const iconDiv = document.createElement('div');
        iconDiv.className = 'lp-app-icon';
        const img = document.createElement('img');
        img.src = `http://glassdock.localhost/icon/${app.icon_key}.png?v=${state.iconRev}`;
        img.alt = app.name;
        img.decoding = 'async';
        img.onerror = () => {
          img.style.display = 'none';
          iconDiv.innerHTML = makeInitialBadge(app.name);
        };
        iconDiv.appendChild(img);

        const label = document.createElement('div');
        label.className = 'lp-app-name';
        label.textContent = app.name;

        card.appendChild(iconDiv);
        card.appendChild(label);

        card.addEventListener('click', (e) => {
          e.stopPropagation();
          launchFromLaunchpad(app, false);
        });
        card.addEventListener('contextmenu', (e) => {
          e.preventDefault();
          e.stopPropagation();
          openLaunchpadAppContextMenu(e, app);
        });
        gridFrag.appendChild(card);
      }
      grid.replaceChildren(gridFrag);
    }

    // Pagination dots
    const dots = document.getElementById('lp-dots');
    dots.innerHTML = '';
    if (totalPages > 1) {
      for (let i = 0; i < totalPages; i++) {
        const dot = document.createElement('button');
        dot.className = 'lp-dot' + (i === state.lpPage ? ' active' : '');
        dot.title = `Page ${i + 1}`;
        dot.addEventListener('click', (e) => {
          e.stopPropagation();
          state.lpPage = i;
          renderLaunchpad();
        });
        dots.appendChild(dot);
      }
    }
  }

  // =========================================================================
  // CONFIGS MODAL & DIALOGS
  // =========================================================================
  function openConfigs(tab = 'appearance') {
    closeAllFlyouts(false);
    state.configsOpen = true;
    state.configsTab = tab;
    document.getElementById('modal-backdrop').classList.add('open');
    document.getElementById('configs-modal').style.display = 'flex';
    document.getElementById('prompt-dialog').classList.remove('open');
    renderConfigsModal();
    reportHitRects(true);
  }

  function closeConfigs() {
    state.configsOpen = false;
    state.promptOpen = false;
    document.getElementById('modal-backdrop').classList.remove('open');
    document.getElementById('configs-modal').style.display = 'none';
    document.getElementById('prompt-dialog').classList.remove('open');
    reportHitRects(true);
    setTimeout(() => {
      if (!state.configsOpen && !state.launchpadOpen) {
        syncAllGlassPositions();
        reportHitRects(true);
      }
    }, 80);
  }

  function patchConfig(patch) {
    if (!state.config) return;
    if (patch.dock) Object.assign(state.config.dock, patch.dock);
    if (patch.weather) Object.assign(state.config.weather, patch.weather);
    applyConfigVisuals();
    send('update_config', { patch });
  }

  function renderConfigsModal() {
    if (!state.config) return;
    document.querySelectorAll('#cfg-tabs .modal-tab').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.tab === state.configsTab);
    });

    const d = state.config.dock;
    const w = state.config.weather;
    const body = document.getElementById('cfg-modal-body');

    if (state.configsTab === 'appearance') {
      const dockStyle = d.dock_style || 'muelle';
      const fontStyle = d.font_style || 'macos';
      body.innerHTML = `
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Dock &amp; Bar Style</div>
            <div class="cfg-row-desc">Unified Muelle Liquid Glass Dock + Top Menu Bar &amp; Notch, or Classic 3-Pill Dock</div>
          </div>
          <div class="cfg-control">
            <select id="cfg-dock-style" class="cfg-select" aria-label="Dock style">
              <option value="muelle" ${dockStyle === 'muelle' ? 'selected' : ''}>Muelle Glass + Top Bar</option>
              <option value="classic" ${dockStyle === 'classic' ? 'selected' : ''}>Classic 3-Pill Dock</option>
            </select>
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Font &amp; Typography</div>
            <div class="cfg-row-desc">macOS San Francisco typography (SF Pro / Inter v4.1 optical sizing &amp; CoreText smoothing)</div>
          </div>
          <div class="cfg-control">
            <select id="cfg-font-style" class="cfg-select" aria-label="Font style">
              <option value="macos" ${fontStyle === 'macos' ? 'selected' : ''}>macOS (SF Pro / Inter)</option>
              <option value="jakarta" ${fontStyle === 'jakarta' ? 'selected' : ''}>Plus Jakarta Sans</option>
              <option value="segoe" ${fontStyle === 'segoe' ? 'selected' : ''}>Segoe UI (Windows)</option>
            </select>
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Window Corners</div>
            <div class="cfg-row-desc">macOS-style anti-aliased rounded corners, glass rim &amp; drop shadow (12px recommended).</div>
          </div>
          <div class="cfg-control">
            <select id="cfg-window-corners" class="cfg-select" aria-label="Window corner radius">
              ${[0, 8, 10, 12, 14, 16, 20].map(r =>
                `<option value="${r}" ${d.window_corner_radius === r ? 'selected' : ''}>${r ? r + ' px' : 'Off'}</option>`
              ).join('')}
            </select>
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Dock Icon Size</div>
            <div class="cfg-row-desc">Base icon size in pixels (${d.icon_size}px)</div>
          </div>
          <div class="cfg-control" style="width:170px">
            <input id="cfg-icon-size" type="range" min="24" max="68" value="${d.icon_size}" class="glass-range" />
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Hover Magnification</div>
            <div class="cfg-row-desc">macOS fish-eye hover scale (${d.magnification.toFixed(2)}×)</div>
          </div>
          <div class="cfg-control" style="width:170px">
            <input id="cfg-mag" type="range" min="100" max="185" value="${Math.round(d.magnification * 100)}" class="glass-range" />
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Glass Rendering Engine</div>
            <div class="cfg-row-desc">Auto adapts smoothly over desktop wallpaper vs app windows</div>
          </div>
          <div class="cfg-control">
            <select id="cfg-glass-mode" class="cfg-select">
              <option value="auto" ${d.glass_mode === 'auto' ? 'selected' : ''}>Auto Liquid Glass</option>
              <option value="wallpaper" ${d.glass_mode === 'wallpaper' ? 'selected' : ''}>Wallpaper Frosted</option>
              <option value="dark" ${d.glass_mode === 'dark' ? 'selected' : ''}>Dark Translucent</option>
            </select>
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Frost Blur Intensity</div>
            <div class="cfg-row-desc">Liquid glass blur radius (${d.blur_strength}px)</div>
          </div>
          <div class="cfg-control" style="width:170px">
            <input id="cfg-blur" type="range" min="10" max="44" value="${d.blur_strength}" class="glass-range" />
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Bottom Floating Margin</div>
            <div class="cfg-row-desc">Distance from bottom screen edge (${d.bottom_margin}px)</div>
          </div>
          <div class="cfg-control" style="width:170px">
            <input id="cfg-margin" type="range" min="3" max="36" value="${d.bottom_margin}" class="glass-range" />
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Accent Color</div>
            <div class="cfg-row-desc">Highlights active tiles, sliders, and calendar today</div>
          </div>
          <div class="cfg-control accent-swatches" id="cfg-accents">
            ${ACCENT_PRESETS.map(
              (c) => `<button class="accent-swatch ${d.accent_color.toLowerCase() === c.toLowerCase() ? 'active' : ''}" data-color="${c}" style="background:${c}"></button>`
            ).join('')}
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">24-Hour Clock & Language</div>
            <div class="cfg-row-desc">Format time and calendar labels (English / Tiếng Việt)</div>
          </div>
          <div class="cfg-control">
            <select id="cfg-lang" class="cfg-select">
              <option value="en" ${d.language === 'en' ? 'selected' : ''}>English</option>
              <option value="vi" ${d.language === 'vi' ? 'selected' : ''}>Tiếng Việt</option>
            </select>
            <label class="switch"><input id="cfg-24h" type="checkbox" ${d.clock_24h ? 'checked' : ''} /><span class="switch-slider"></span></label>
          </div>
        </div>
      `;

      const bindSlider = (id, min, max, onChange) => {
        const el = document.getElementById(id);
        const updateFill = () => {
          const pct = ((Number(el.value) - min) / (max - min)) * 100;
          el.style.setProperty('--pct', `${pct}%`);
        };
        updateFill();
        el.addEventListener('input', () => {
          updateFill();
          onChange(Number(el.value));
        });
      };

      document.getElementById('cfg-dock-style').addEventListener('change', (e) => {
        patchConfig({ dock: { dock_style: e.target.value } });
        renderDock();
      });
      document.getElementById('cfg-font-style').addEventListener('change', (e) => {
        patchConfig({ dock: { font_style: e.target.value } });
      });
      document.getElementById('cfg-window-corners').addEventListener('change', (e) => {
        patchConfig({ dock: { window_corner_radius: Number(e.target.value) } });
      });
      bindSlider('cfg-icon-size', 24, 68, (v) => {
        patchConfig({ dock: { icon_size: v } });
        renderDock();
      });
      bindSlider('cfg-mag', 100, 185, (v) => patchConfig({ dock: { magnification: v / 100 } }));
      let blurDebounce = null;
      bindSlider('cfg-blur', 10, 44, (v) => {
        clearTimeout(blurDebounce);
        blurDebounce = setTimeout(() => patchConfig({ dock: { blur_strength: v } }), 120);
      });
      bindSlider('cfg-margin', 4, 36, (v) => patchConfig({ dock: { bottom_margin: v } }));
      document.getElementById('cfg-glass-mode').addEventListener('change', (e) => patchConfig({ dock: { glass_mode: e.target.value } }));
      document.getElementById('cfg-lang').addEventListener('change', (e) => {
        patchConfig({ dock: { language: e.target.value } });
        renderQuickSettings();
        renderCalendar();
        renderWeather();
      });
      document.getElementById('cfg-24h').addEventListener('change', (e) => {
        patchConfig({ dock: { clock_24h: e.target.checked } });
        updateClock();
      });
      document.querySelectorAll('#cfg-accents .accent-swatch').forEach((sw) => {
        sw.addEventListener('click', () => {
          patchConfig({ dock: { accent_color: sw.dataset.color } });
          renderConfigsModal();
        });
      });
    } else if (state.configsTab === 'behavior') {
      const islandOn = d.dynamic_island_enabled !== false;
      body.innerHTML = `
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Dynamic Island (Native Rust · DynamicRust)</div>
            <div class="cfg-row-desc">Pure Direct2D/D3D11 Liquid Glass Island — Live Lyrics, Media, Focus Timer &amp; File Shelf (~0% idle CPU)</div>
          </div>
          <label class="switch"><input id="cfg-island-on" type="checkbox" ${islandOn ? 'checked' : ''} /><span class="switch-slider"></span></label>
        </div>
        <div class="cfg-row" style="${islandOn ? '' : 'opacity:0.45;pointer-events:none'}">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Dynamic Island Controls</div>
            <div class="cfg-row-desc">Customize Liquid Glass, Lyrics, Zodiac themes &amp; behavior in built-in Studio</div>
          </div>
          <div style="display:flex;gap:8px;flex-shrink:0">
            <button id="btn-island-toggle" class="cfg-btn" style="white-space:nowrap">Show / Hide</button>
            <button id="btn-island-studio" class="cfg-btn primary" style="white-space:nowrap">Open Studio ⚙</button>
          </div>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Dynamic Island Hotkey</div>
            <div class="cfg-row-desc">Show or hide Dynamic Island from anywhere</div>
          </div>
          <select id="cfg-island-hotkey" class="cfg-select">
            <option value="Alt+D" ${(d.island_hotkey || 'Alt+D') === 'Alt+D' ? 'selected' : ''}>Alt + D</option>
            <option value="Alt+I" ${d.island_hotkey === 'Alt+I' ? 'selected' : ''}>Alt + I</option>
            <option value="Ctrl+Shift+D" ${d.island_hotkey === 'Ctrl+Shift+D' ? 'selected' : ''}>Ctrl + Shift + D</option>
            <option value="Alt+Shift+Space" ${d.island_hotkey === 'Alt+Shift+Space' ? 'selected' : ''}>Alt + Shift + Space</option>
            <option value="Disabled" ${d.island_hotkey === 'Disabled' ? 'selected' : ''}>Disabled</option>
          </select>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Hide Default Windows Taskbar</div>
            <div class="cfg-row-desc">Safely hides the native taskbar while GlassDock runs (auto-restored on exit)</div>
          </div>
          <label class="switch"><input id="cfg-hide-tb" type="checkbox" ${d.hide_windows_taskbar ? 'checked' : ''} /><span class="switch-slider"></span></label>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Start GlassDock with Windows</div>
            <div class="cfg-row-desc">Automatically launch when you sign in to Windows</div>
          </div>
          <label class="switch"><input id="cfg-startup" type="checkbox" ${d.start_with_windows ? 'checked' : ''} /><span class="switch-slider"></span></label>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Show Weather Widget</div>
            <div class="cfg-row-desc">Display live temperature pill on bottom-left</div>
          </div>
          <label class="switch"><input id="cfg-show-weather" type="checkbox" ${d.show_weather ? 'checked' : ''} /><span class="switch-slider"></span></label>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Show Media Mini-Player</div>
            <div class="cfg-row-desc">Automatically expand media controls when audio/video plays</div>
          </div>
          <label class="switch"><input id="cfg-show-media" type="checkbox" ${d.show_media ? 'checked' : ''} /><span class="switch-slider"></span></label>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Show Recycle Bin in Dock</div>
            <div class="cfg-row-desc">Pin Recycle Bin on the right side of the center dock</div>
          </div>
          <label class="switch"><input id="cfg-show-bin" type="checkbox" ${d.show_recycle_bin ? 'checked' : ''} /><span class="switch-slider"></span></label>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Global Launchpad Hotkey</div>
            <div class="cfg-row-desc">Open fullscreen App Launcher from anywhere</div>
          </div>
          <select id="cfg-hotkey" class="cfg-select">
            <option value="Alt+Space" ${d.hotkey === 'Alt+Space' ? 'selected' : ''}>Alt + Space</option>
            <option value="Ctrl+Shift+Space" ${d.hotkey === 'Ctrl+Shift+Space' ? 'selected' : ''}>Ctrl + Shift + Space</option>
            <option value="Disabled" ${d.hotkey === 'Disabled' ? 'selected' : ''}>Disabled</option>
          </select>
        </div>
      `;

      document.getElementById('cfg-island-on').addEventListener('change', (e) => {
        patchConfig({ dock: { dynamic_island_enabled: e.target.checked } });
        renderConfigsModal();
      });
      document.getElementById('btn-island-toggle').addEventListener('click', () => send('island_toggle_visible'));
      document.getElementById('btn-island-studio').addEventListener('click', () => {
        closeConfigsModal();
        send('island_open_studio');
      });
      document.getElementById('cfg-island-hotkey').addEventListener('change', (e) => patchConfig({ dock: { island_hotkey: e.target.value } }));
      document.getElementById('cfg-hide-tb').addEventListener('change', (e) => patchConfig({ dock: { hide_windows_taskbar: e.target.checked } }));
      document.getElementById('cfg-startup').addEventListener('change', (e) => patchConfig({ dock: { start_with_windows: e.target.checked } }));
      document.getElementById('cfg-show-weather').addEventListener('change', (e) => patchConfig({ dock: { show_weather: e.target.checked } }));
      document.getElementById('cfg-show-media').addEventListener('change', (e) => patchConfig({ dock: { show_media: e.target.checked } }));
      document.getElementById('cfg-show-bin').addEventListener('change', (e) => {
        patchConfig({ dock: { show_recycle_bin: e.target.checked } });
        renderDock();
      });
      document.getElementById('cfg-hotkey').addEventListener('change', (e) => patchConfig({ dock: { hotkey: e.target.value } }));
    } else if (state.configsTab === 'weather') {
      body.innerHTML = `
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Temperature Unit</div>
            <div class="cfg-row-desc">Switch between Celsius (°C) and Fahrenheit (°F)</div>
          </div>
          <select id="cfg-w-unit" class="cfg-select">
            <option value="C" ${w.unit === 'C' ? 'selected' : ''}>Celsius (°C)</option>
            <option value="F" ${w.unit === 'F' ? 'selected' : ''}>Fahrenheit (°F)</option>
          </select>
        </div>
        <div class="cfg-row" style="flex-direction:column;align-items:stretch">
          <div style="display:flex;justify-content:space-between;align-items:center;gap:10px">
            <div class="cfg-row-text">
              <div class="cfg-row-label">Location (${escapeHtml(state.weather ? state.weather.city : 'Auto')})</div>
              <div class="cfg-row-desc">Search a city or use automatic IP geolocation</div>
            </div>
            <button id="btn-w-auto" class="cfg-btn">Auto-detect</button>
          </div>
          <div style="display:flex;gap:8px;margin-top:8px">
            <input id="cfg-city-input" class="cfg-input" style="flex:1" placeholder="Search city (e.g. Ha Noi, Tokyo, London)..." value="${escapeHtml(w.city || '')}" />
            <button id="btn-city-search" class="cfg-btn primary">Search</button>
          </div>
          <div id="cfg-city-results" class="city-results-list"></div>
        </div>
      `;

      document.getElementById('cfg-w-unit').addEventListener('change', (e) => {
        patchConfig({ weather: { unit: e.target.value } });
        send('refresh_weather');
      });
      document.getElementById('btn-w-auto').addEventListener('click', () => {
        send('set_weather_city', { city: '', latitude: null, longitude: null });
        showToast('Auto-detecting location...');
      });
      const doSearch = () => {
        const q = document.getElementById('cfg-city-input').value.trim();
        if (q.length >= 2) send('search_city', { query: q });
      };
      document.getElementById('btn-city-search').addEventListener('click', doSearch);
      document.getElementById('cfg-city-input').addEventListener('keydown', (e) => {
        if (e.key === 'Enter') doSearch();
      });
      renderCityResults();
    } else if (state.configsTab === 'system') {
      if (state.installedApps.length === 0) fetchInstalledApps();
      send('get_ram_stats');
      const rs = state.ramStats;
      const ramDesc = rs
        ? `Native (GlassDock + Island + Corners): ${rs.native_pm_mb.toFixed(1)} MB · WebView2: ${rs.webview_pm_mb.toFixed(1)} MB · Total Private: ${rs.total_pm_mb.toFixed(1)} MB (WS ${rs.total_ws_mb.toFixed(1)} MB)`
        : 'Measuring live Private & Working Set RAM...';
      body.innerHTML = `
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Memory Optimizer (Ultra-Low RAM)</div>
            <div id="cfg-ram-desc" class="cfg-row-desc">${ramDesc}</div>
          </div>
          <button id="btn-sys-trim-ram" class="cfg-btn primary">Trim RAM Now</button>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Rescan Installed Applications</div>
            <div class="cfg-row-desc">Refresh Start Menu, Store apps, and extracted icons (${state.installedApps.length} apps indexed)</div>
          </div>
          <button id="btn-sys-rescan" class="cfg-btn">Rescan Now</button>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Clear Icon Cache</div>
            <div class="cfg-row-desc">Re-extract crisp high-resolution app icons from Windows Shell</div>
          </div>
          <button id="btn-sys-clear-icons" class="cfg-btn">Clear Cache</button>
        </div>
        <div class="cfg-row">
          <div class="cfg-row-text">
            <div class="cfg-row-label">Reset All Settings</div>
            <div class="cfg-row-desc">Restore GlassDock appearance and defaults</div>
          </div>
          <button id="btn-sys-reset" class="cfg-btn danger">Reset Defaults</button>
        </div>
        <div style="text-align:center;font-size:11px;color:var(--text-muted);padding-top:6px">
          GlassDock v1.0.1 · Embedded Dynamic Island powered by DynamicRust (AndrewQng) · GPL-3.0
        </div>
      `;

      document.getElementById('btn-sys-trim-ram').addEventListener('click', () => {
        send('trim_ram');
      });
      document.getElementById('btn-sys-rescan').addEventListener('click', () => {
        send('rescan_apps');
        showToast('Rescanning Windows apps...');
      });
      document.getElementById('btn-sys-clear-icons').addEventListener('click', () => {
        send('clear_icon_cache');
        showToast('Icon cache cleared & rebuilding...');
      });
      document.getElementById('btn-sys-reset').addEventListener('click', () => {
        send('reset_config');
        showToast('Settings restored to defaults');
      });
    }
  }

  function renderCityResults() {
    const wrap = document.getElementById('cfg-city-results');
    if (!wrap) return;
    wrap.innerHTML = '';
    for (const c of state.cityResults) {
      const btn = document.createElement('button');
      btn.className = 'city-result-btn';
      btn.textContent = [c.name, c.admin1, c.country].filter(Boolean).join(', ');
      btn.addEventListener('click', () => {
        send('set_weather_city', { city: c.name, latitude: c.latitude, longitude: c.longitude });
        state.cityResults = [];
        wrap.innerHTML = '';
        showToast(`Weather location set to ${c.name}`);
      });
      wrap.appendChild(btn);
    }
  }

  let promptCallback = null;
  function openPromptDialog({ title, desc, html, confirmLabel = 'Confirm', danger = false, onConfirm }) {
    state.promptOpen = true;
    promptCallback = onConfirm;
    document.getElementById('modal-backdrop').classList.add('open');
    document.getElementById('configs-modal').style.display = 'none';
    const dlg = document.getElementById('prompt-dialog');
    dlg.classList.add('open');
    document.getElementById('prompt-title').textContent = title;
    document.getElementById('prompt-desc').textContent = desc || '';
    document.getElementById('prompt-inputs').innerHTML = html || '';
    const okBtn = document.getElementById('btn-prompt-ok');
    okBtn.textContent = confirmLabel;
    okBtn.className = danger ? 'cfg-btn danger' : 'cfg-btn primary';
    reportHitRects(true);
  }

  function openNewCategoryPrompt() {
    const colors = ['#60A5FA', '#34D399', '#FB923C', '#A78BFA', '#F43F5E', '#FACC15', '#38BDF8'];
    let pickedColor = colors[0];
    openPromptDialog({
      title: 'New Category',
      desc: 'Create a custom category pill for organizing Launchpad apps.',
      html: `
        <input id="new-cat-name" class="cfg-input" style="width:100%;margin-bottom:10px" placeholder="Category name..." maxlength="24" />
        <div class="accent-swatches" id="new-cat-colors">
          ${colors.map((c, idx) => `<button type="button" class="accent-swatch ${idx === 0 ? 'active' : ''}" data-c="${c}" style="background:${c}"></button>`).join('')}
        </div>
      `,
      confirmLabel: 'Create',
      onConfirm: () => {
        const name = (document.getElementById('new-cat-name').value || '').trim();
        if (!name) return;
        send('add_category', { name, color: pickedColor });
      },
    });
    document.querySelectorAll('#new-cat-colors .accent-swatch').forEach((sw) => {
      sw.addEventListener('click', () => {
        pickedColor = sw.dataset.c;
        document.querySelectorAll('#new-cat-colors .accent-swatch').forEach((s) => s.classList.remove('active'));
        sw.classList.add('active');
      });
    });
    setTimeout(() => {
      const inp = document.getElementById('new-cat-name');
      if (inp) inp.focus();
    }, 30);
  }

  // =========================================================================
  // STATIC ICON HYDRATION & EVENT LISTENERS
  // =========================================================================
  function hydrateStaticIcons() {
    document.getElementById('btn-mini-prev').innerHTML = Icons.prev(13);
    document.getElementById('btn-mini-play').innerHTML = Icons.play(13);
    document.getElementById('btn-mini-next').innerHTML = Icons.next(13);
    document.getElementById('btn-media-prev').innerHTML = Icons.prev(17);
    document.getElementById('btn-media-play').innerHTML = Icons.play(18);
    document.getElementById('btn-media-next').innerHTML = Icons.next(17);

    document.getElementById('btn-tray-overflow').innerHTML = Icons.chevronUp(14);
    document.getElementById('btn-audio').innerHTML = Icons.volume(50, false, 16);
    document.getElementById('btn-quick').innerHTML = Icons.sliders(15);
    document.getElementById('btn-notif').innerHTML = Icons.bell(14);

    document.getElementById('btn-cal-prev').innerHTML = Icons.chevronLeft(15);
    document.getElementById('btn-cal-next').innerHTML = Icons.chevronRight(15);
    document.getElementById('qs-bright-icon').innerHTML = Icons.sun(16);
    document.getElementById('qs-vol-icon').innerHTML = Icons.volume(50, false, 16);
    document.getElementById('qs-settings-btn').innerHTML = Icons.gear(16);
    document.getElementById('more-sound-chev').innerHTML = Icons.chevronRight(14);

    document.getElementById('btn-topbar-brand').innerHTML = Icons.muelleBrand(13);
    document.getElementById('lp-search-icon').innerHTML = Icons.search(14);
    document.getElementById('icon-lp-sort').innerHTML = Icons.sort(13);
    document.getElementById('icon-lp-add').innerHTML = Icons.plus(13);
    document.getElementById('icon-lp-cfg').innerHTML = Icons.sliders(13);
    document.getElementById('btn-lp-bottom-settings').innerHTML = Icons.gear(15);
    document.getElementById('btn-lp-power').innerHTML = Icons.power(15);
  }

  function wireEvents() {
    setupDockMouseEvents();

    // Top menu bar & bottom dock buttons
    document.getElementById('btn-topbar-brand').addEventListener('click', (e) => { e.stopPropagation(); toggleLaunchpad(); });
    document.getElementById('dock-weather-card').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('weather'); });
    document.getElementById('dock-weather-card').addEventListener('mousemove', (e) => {
      e.stopPropagation();
      if (dockMouseX !== null) {
        dockMouseX = null;
        hideDockTooltip();
        startDockAnimationLoop();
      }
    });
    document.getElementById('btn-weather-chip').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('weather'); });
    document.getElementById('btn-media-mini').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('media'); });
    document.getElementById('btn-clock').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('calendar'); });
    document.getElementById('btn-quick').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('quick'); });
    document.getElementById('btn-audio').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('audio'); });
    document.getElementById('btn-tray-overflow').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('tray'); });
    document.getElementById('btn-tray-pin-mode').addEventListener('click', (e) => {
      e.stopPropagation();
      state.trayPinEditMode = !state.trayPinEditMode;
      renderTrayFlyout();
    });
    document.getElementById('btn-notif').addEventListener('click', (e) => { e.stopPropagation(); toggleFlyout('notif'); });
    document.getElementById('btn-ime-mode').addEventListener('click', (e) => {
      e.stopPropagation();
      closeAllFlyouts();
      send('toggle_ime_mode');
    });
    document.getElementById('btn-ime-mode').addEventListener('contextmenu', (e) => {
      e.preventDefault();
      e.stopPropagation();
      toggleFlyout('ime');
    });
    document.getElementById('btn-input-lang').addEventListener('click', (e) => {
      e.stopPropagation();
      toggleFlyout('ime');
    });
    document.getElementById('btn-input-lang').addEventListener('contextmenu', (e) => {
      e.preventDefault();
      e.stopPropagation();
      closeAllFlyouts();
      send('cycle_input_lang');
    });

    // Mouse wheel volume control directly on speaker pill button
    document.getElementById('btn-audio').addEventListener('wheel', (e) => {
      e.preventDefault();
      const delta = e.deltaY < 0 ? 4 : -4;
      const next = Math.max(0, Math.min(100, (state.audio.volume || 0) + delta));
      state.audio.volume = next;
      state.audio.muted = false;
      renderAudio();
      send('set_volume', { value: next });
    }, { passive: false });

    // Media playback controls
    const bindMedia = (id, cmd) => document.getElementById(id).addEventListener('click', (e) => { e.stopPropagation(); send(cmd); });
    bindMedia('btn-mini-prev', 'media_prev');
    bindMedia('btn-mini-play', 'media_play_pause');
    bindMedia('btn-mini-next', 'media_next');
    bindMedia('btn-media-prev', 'media_prev');
    bindMedia('btn-media-play', 'media_play_pause');
    bindMedia('btn-media-next', 'media_next');

    // Media seek slider
    const seekRange = document.getElementById('media-seek-range');
    seekRange.addEventListener('pointerdown', () => { state.mediaSeeking = true; });
    seekRange.addEventListener('input', () => {
      const val = Number(seekRange.value);
      const dur = Math.max(1, state.media.duration_secs || 1);
      seekRange.style.setProperty('--pct', `${((val / dur) * 100).toFixed(1)}%`);
      document.getElementById('media-time-cur').textContent = formatDuration(val);
    });
    const finishSeek = () => {
      if (!state.mediaSeeking) return;
      state.mediaSeeking = false;
      const secs = Number(seekRange.value);
      state.media.position_secs = secs;
      state.mediaLastSyncTs = Date.now();
      send('media_seek', { seconds: secs });
    };
    seekRange.addEventListener('pointerup', finishSeek);
    seekRange.addEventListener('change', finishSeek);

    // Volume & Brightness sliders (debounced brightness, instant volume)
    const onVolInput = (val) => {
      const v = Number(val);
      state.audio.volume = v;
      state.audio.muted = false;
      renderAudio();
      send('set_volume', { value: v });
    };
    document.getElementById('audio-vol-range').addEventListener('input', (e) => onVolInput(e.target.value));
    document.getElementById('qs-vol-range').addEventListener('input', (e) => onVolInput(e.target.value));
    document.getElementById('audio-mute-btn').addEventListener('click', () => send('toggle_mute'));
    document.getElementById('qs-vol-icon').addEventListener('click', () => send('toggle_mute'));
    document.getElementById('btn-more-sound').addEventListener('click', () => {
      closeAllFlyouts();
      send('open_uri', { uri: 'ms-settings:sound' });
    });
    document.getElementById('qs-settings-btn').addEventListener('click', () => openConfigs('appearance'));

    let brightTimer = null;
    document.getElementById('qs-bright-range').addEventListener('input', (e) => {
      const v = Number(e.target.value);
      state.quick.brightness = v;
      setRangeFill(e.target, v);
      clearTimeout(brightTimer);
      brightTimer = setTimeout(() => send('set_brightness', { value: v }), 70);
    });

    // Calendar navigation
    document.getElementById('btn-cal-prev').addEventListener('click', () => {
      state.calViewMonth -= 1;
      if (state.calViewMonth < 1) { state.calViewMonth = 12; state.calViewYear -= 1; }
      send('get_calendar', { year: state.calViewYear, month: state.calViewMonth });
    });
    document.getElementById('btn-cal-next').addEventListener('click', () => {
      state.calViewMonth += 1;
      if (state.calViewMonth > 12) { state.calViewMonth = 1; state.calViewYear += 1; }
      send('get_calendar', { year: state.calViewYear, month: state.calViewMonth });
    });
    document.getElementById('btn-cal-today').addEventListener('click', () => {
      const now = new Date();
      state.calViewYear = now.getFullYear();
      state.calViewMonth = now.getMonth() + 1;
      state.calSelectedKey = `${now.getFullYear()}-${now.getMonth() + 1}-${now.getDate()}`;
      send('get_calendar', { year: state.calViewYear, month: state.calViewMonth });
    });

    // Weather refresh
    document.getElementById('btn-weather-refresh').addEventListener('click', () => {
      send('refresh_weather');
      showToast('Refreshing weather...');
    });

    // Tray overflow & notif actions
    document.getElementById('btn-tray-configs').addEventListener('click', () => openConfigs('appearance'));
    document.getElementById('btn-tray-toggle-taskbar').addEventListener('click', () => {
      if (!state.config) return;
      const next = !state.config.dock.hide_windows_taskbar;
      patchConfig({ dock: { hide_windows_taskbar: next } });
      showToast(next ? 'Windows Taskbar hidden' : 'Windows Taskbar restored');
    });
    document.getElementById('btn-tray-taskmgr').addEventListener('click', () => { closeAllFlyouts(); send('open_uri', { uri: 'taskmgr' }); });
    document.getElementById('btn-tray-winsettings').addEventListener('click', () => { closeAllFlyouts(); send('open_uri', { uri: 'ms-settings:' }); });
    document.getElementById('btn-tray-quit').addEventListener('click', () => send('quit_app'));
    document.getElementById('btn-open-action-center').addEventListener('click', () => { closeAllFlyouts(); send('open_action_center'); });

    // Launchpad interactions
    const lpOverlay = document.getElementById('launchpad-overlay');
    lpOverlay.addEventListener('click', (e) => {
      hideContextMenu();
      document.getElementById('sort-popover').classList.remove('open');
      document.getElementById('power-popover').classList.remove('open');
      if (e.target === lpOverlay || e.target.id === 'lp-shell' || e.target.id === 'lp-grid-viewport' || e.target.id === 'lp-grid') {
        toggleLaunchpad(false);
      }
    });

    const lpInput = document.getElementById('lp-search-input');
    const lpClear = document.getElementById('lp-search-clear');
    lpInput.addEventListener('input', () => {
      state.lpQuery = lpInput.value;
      state.lpPage = 0;
      lpClear.classList.toggle('visible', state.lpQuery.length > 0);
      renderLaunchpad();
    });
    lpClear.addEventListener('click', (e) => {
      e.stopPropagation();
      state.lpQuery = '';
      lpInput.value = '';
      lpClear.classList.remove('visible');
      state.lpPage = 0;
      renderLaunchpad();
      lpInput.focus();
    });

    // Launchpad wheel pagination
    let wheelLock = false;
    lpOverlay.addEventListener('wheel', (e) => {
      if (!state.launchpadOpen || state.configsOpen || state.promptOpen) return;
      if (wheelLock || Math.abs(e.deltaY) < 8) return;
      wheelLock = true;
      setTimeout(() => { wheelLock = false; }, 220);
      const totalPages = Math.max(1, Math.ceil(getFilteredLaunchpadApps().length / Math.max(12, state.lpCols * state.lpRows)));
      if (e.deltaY > 0 && state.lpPage < totalPages - 1) {
        state.lpPage++;
        renderLaunchpad();
      } else if (e.deltaY < 0 && state.lpPage > 0) {
        state.lpPage--;
        renderLaunchpad();
      }
    });

    // Launchpad Sort, Add Apps, Configs, Power
    document.getElementById('btn-lp-sort').addEventListener('click', (e) => {
      e.stopPropagation();
      document.getElementById('sort-popover').classList.toggle('open');
    });
    document.querySelectorAll('#sort-popover [data-sort]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        document.getElementById('sort-popover').classList.remove('open');
        patchConfig({ dock: { launchpad_sort: btn.dataset.sort } });
        renderLaunchpad();
      });
    });
    document.getElementById('btn-lp-add').addEventListener('click', (e) => {
      e.stopPropagation();
      send('add_custom_app');
    });
    document.getElementById('btn-lp-configs').addEventListener('click', (e) => {
      e.stopPropagation();
      openConfigs('appearance');
    });
    document.getElementById('btn-lp-bottom-settings').addEventListener('click', (e) => {
      e.stopPropagation();
      openConfigs('appearance');
    });
    document.getElementById('btn-lp-power').addEventListener('click', (e) => {
      e.stopPropagation();
      document.getElementById('power-popover').classList.toggle('open');
    });
    document.querySelectorAll('#power-popover [data-power]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        document.getElementById('power-popover').classList.remove('open');
        const action = btn.dataset.power;
        if (action === 'restart' || action === 'shutdown') {
          openPromptDialog({
            title: action === 'restart' ? 'Restart PC?' : 'Shut Down PC?',
            desc: 'All unsaved work in open applications may be lost.',
            confirmLabel: action === 'restart' ? 'Restart Now' : 'Shut Down',
            danger: true,
            onConfirm: () => send('power_action', { action }),
          });
        } else {
          toggleLaunchpad(false, { restoreFocus: false });
          send('power_action', { action });
        }
      });
    });

    // Configs Modal events
    document.getElementById('btn-close-configs').addEventListener('click', closeConfigs);
    document.getElementById('modal-backdrop').addEventListener('click', (e) => {
      if (e.target.id === 'modal-backdrop') closeConfigs();
    });
    document.querySelectorAll('#cfg-tabs .modal-tab').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.configsTab = btn.dataset.tab;
        renderConfigsModal();
      });
    });
    document.getElementById('btn-prompt-cancel').addEventListener('click', closeConfigs);
    document.getElementById('btn-prompt-ok').addEventListener('click', () => {
      const cb = promptCallback;
      closeConfigs();
      if (cb) cb();
    });

    // Global keyboard navigation
    window.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        if (state.promptOpen || state.configsOpen) {
          closeConfigs();
        } else if (state.launchpadOpen) {
          toggleLaunchpad(false);
        } else if (state.activeFlyout || document.getElementById('context-menu').classList.contains('open')) {
          closeAllFlyouts();
        }
        return;
      }

      if (state.launchpadOpen && !state.configsOpen && !state.promptOpen) {
        const inp = document.getElementById('lp-search-input');
        const canPageWithArrows = document.activeElement !== inp || inp.value === '';
        if (e.key === 'ArrowRight' && canPageWithArrows) {
          e.preventDefault();
          const totalPages = Math.max(1, Math.ceil(getFilteredLaunchpadApps().length / Math.max(12, state.lpCols * state.lpRows)));
          if (state.lpPage < totalPages - 1) { state.lpPage++; renderLaunchpad(); }
        } else if (e.key === 'ArrowLeft' && canPageWithArrows) {
          e.preventDefault();
          if (state.lpPage > 0) { state.lpPage--; renderLaunchpad(); }
        } else if (e.key === 'Enter' && document.activeElement === inp) {
          const first = getFilteredLaunchpadApps()[0];
          if (first) launchFromLaunchpad(first, false);
        } else if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey && document.activeElement !== inp) {
          inp.focus();
        }
      }
    });

    // Close context menu on any background click
    window.addEventListener('click', () => {
      hideContextMenu();
    });

    window.addEventListener('resize', () => {
      const prevCols = state.lpCols;
      const prevRows = state.lpRows;
      computeLaunchpadGridDims();
      if (state.launchpadOpen && (state.lpCols !== prevCols || state.lpRows !== prevRows)) renderLaunchpad();
      syncAllGlassPositions();
      reportHitRects(true);
    });

    // Re-sync hit rects & glass alignment automatically whenever #bottom-shell finishes sliding back in
    document.getElementById('bottom-shell').addEventListener('transitionend', (e) => {
      if (e.target === e.currentTarget && e.propertyName === 'transform' && !state.launchpadOpen && !state.configsOpen && !document.body.classList.contains('dock-hidden')) {
        syncAllGlassPositions();
        reportHitRects();
      }
    });
  }

  function needsInstalledApps() {
    return state.launchpadOpen || (state.configsOpen && state.configsTab === 'system');
  }

  async function fetchInstalledApps() {
    try {
      const resp = await fetch('http://glassdock.localhost/api/apps', { cache: 'no-store' });
      if (!resp.ok || !needsInstalledApps()) return;
      const data = await resp.json();
      if (!needsInstalledApps()) return;
      if (Array.isArray(data.apps)) {
        state.installedApps = data.apps;
      }
      if (Array.isArray(data.categories) && state.config) {
        state.config.categories = data.categories;
      }
      if (state.launchpadOpen) renderLaunchpad();
      if (state.configsOpen && state.configsTab === 'system' && state.installedApps.length) renderConfigsModal();
    } catch (e) {
      console.error('Failed to fetch installed apps:', e);
    }
  }

  function escapeHtml(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  // =========================================================================
  // RUST -> FRONTEND EVENT RECEIVER
  // =========================================================================
  window.__GLASSDOCK_RECEIVE__ = function (event, payload) {
    switch (event) {
      case 'init':
        state.config = payload.config;
        state.dockItems = payload.dock_items || [];
        state.installedApps = payload.installed_apps || [];
        state.recycleBin = payload.recycle_bin || state.recycleBin;
        state.desktopState = payload.desktop_state || state.desktopState;
        state.imeState = payload.ime_state || state.imeState;
        state.trayIcons = payload.tray_icons || [];
        state.audio = payload.audio || state.audio;
        state.quick = payload.quick_settings || state.quick;
        state.media = payload.media || state.media;
        state.mediaLastSyncTs = Date.now();
        state.weather = payload.weather || state.weather;
        state.calendar = payload.calendar || state.calendar;
        state.wallVersion = payload.wallpaper_version || 1;
        applyConfigVisuals(true);
        if (!IS_NATIVE_SHELL) {
          renderImePill();
          renderPinnedTrayBar();
          renderDock();
          renderWeather();
          renderMedia();
          renderAudio();
          renderQuickSettings();
          renderCalendar();
          updateClock();
        }
        if (state.launchpadOpen) renderLaunchpad();
        break;

      case 'dock_update':
        if (payload.items) {
          const prevStruct = JSON.stringify(state.dockItems.map((i) => [i.id, i.pinned, i.icon_key]));
          const nextStruct = JSON.stringify(payload.items.map((i) => [i.id, i.pinned, i.icon_key]));
          state.dockItems = payload.items;
          if (prevStruct !== nextStruct) {
            renderDock();
          } else {
            updateDockItemsInPlace(payload.items);
          }
        }
        if (payload.recycle_bin) {
          const changed = payload.recycle_bin.is_empty !== state.recycleBin.is_empty || payload.recycle_bin.count !== state.recycleBin.count;
          state.recycleBin = payload.recycle_bin;
          if (changed) updateRecycleBinInPlace();
        }
        if (payload.desktop_state) {
          const prevDs = state.desktopState;
          state.desktopState = payload.desktop_state;
          if (prevDs.input_lang !== state.desktopState.input_lang) {
            document.getElementById('btn-input-lang').textContent = state.desktopState.input_lang || 'ENG';
          }
          if (
            prevDs.fullscreen_active !== state.desktopState.fullscreen_active ||
            prevDs.window_behind_dock !== state.desktopState.window_behind_dock ||
            prevDs.has_visible_app !== state.desktopState.has_visible_app
          ) {
            applyConfigVisuals();
          }
        }
        break;

      case 'audio_update':
        state.audio = payload;
        renderAudio();
        break;

      case 'quick_settings_update':
        state.quick = payload;
        renderQuickSettings();
        break;

      case 'media_update':
        state.media = payload;
        state.mediaLastSyncTs = Date.now();
        renderMedia();
        break;

      case 'weather_update':
        state.weather = payload;
        renderWeather();
        break;

      case 'calendar_update':
        state.calendar = payload;
        renderCalendar();
        break;

      case 'apps_ready':
        state.iconRev++;
        state.installedApps = [];
        renderDock();
        if (needsInstalledApps()) fetchInstalledApps();
        break;

      case 'apps_update':
        state.installedApps = payload.apps || [];
        if (payload.categories && state.config) {
          state.config.categories = payload.categories;
        }
        if (state.launchpadOpen) renderLaunchpad();
      if (state.configsOpen && state.configsTab === 'system') renderConfigsModal();
        break;

      case 'config_update':
        state.config = payload;
        applyConfigVisuals(true);
        renderDock();
        if (state.launchpadOpen) renderLaunchpad();
        if (state.configsOpen) renderConfigsModal();
        break;

      case 'stats_update':
        state.stats = payload;
        if (state.activeFlyout === 'tray') renderTrayFlyout();
        break;

      case 'ram_stats':
        state.ramStats = payload;
        if (state.configsOpen && state.configsTab === 'system') {
          const el = document.getElementById('cfg-ram-desc');
          if (el && payload) {
            el.textContent = `Native (GlassDock + Island + Corners): ${payload.native_pm_mb.toFixed(1)} MB · WebView2: ${payload.webview_pm_mb.toFixed(1)} MB · Total Private: ${payload.total_pm_mb.toFixed(1)} MB (WS ${payload.total_ws_mb.toFixed(1)} MB)`;
          }
        }
        break;

      case 'tray_update':
        state.trayIcons = Array.isArray(payload) ? payload : [];
        renderPinnedTrayBar();
        if (state.activeFlyout === 'tray') renderTrayFlyout();
        break;

      case 'ime_update':
        state.imeState = payload || null;
        renderImePill();
        if (state.activeFlyout === 'ime') renderImeFlyout();
        break;

      case 'city_results':
        state.cityResults = payload || [];
        renderCityResults();
        break;

      case 'wallpaper_changed':
        state.wallVersion = payload.version || (state.wallVersion + 1);
        applyConfigVisuals(true);
        break;

      case 'toggle_launchpad':
        toggleLaunchpad();
        break;

      case 'open_configs':
        openConfigs('appearance');
        break;

      case 'open_flyout':
        if (payload && payload.name) {
          toggleFlyout(payload.name);
        }
        break;

      case 'close_all_panels':
        if (state.launchpadOpen) closeLaunchpad();
        if (state.configsOpen) closeConfigs();
        closeAllFlyouts();
        break;

      case 'dismiss_flyouts':
        closeAllFlyouts();
        break;

      case 'dock_mouse_leave':
        onDockMouseLeave();
        break;

      case 'toast':
        if (payload && payload.message) showToast(payload.message);
        break;
    }
  };

  // =========================================================================
  // BOOTSTRAP
  // =========================================================================
  hydrateStaticIcons();
  wireEvents();
  updateClock();
  setInterval(updateClock, 1000);
  send('ready');
})();
