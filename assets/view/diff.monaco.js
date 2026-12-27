(function () {
  'use strict';

  const T0 = performance.now();
  const tlog = (label) => {
    const ms = (performance.now() - T0).toFixed(0);
    console.log('[code-checkex TIMING] +' + ms + 'ms ' + label);
  };
  tlog('script start');

  const vscodeApi = acquireVsCodeApi();
  const monacoBase = window.__MONACO_BASE__;
  let monacoReady = false;
  let dispatchMessage = null;
  const pendingMessages = [];
  const IME_KEY_CODE = 229;

  window.addEventListener('message', (event) => {
    const msg = event.data;
    if (!msg) { return; }
    if (monacoReady && dispatchMessage) {
      dispatchMessage(msg);
    } else {
      pendingMessages.push(msg);
    }
  });

  require.config({ paths: { vs: monacoBase } });

  window.MonacoEnvironment = {
    getWorkerUrl: function () {
      const blob = new Blob(['self.onmessage=function(){};'], { type: 'text/javascript' });
      return URL.createObjectURL(blob);
    },
  };

  tlog('require(edcore.main) called');
  const skeleton = document.getElementById('skeleton');
  require(['vs/editor/edcore.main', 'vs/basic-languages/monaco.contribution'], function () {
    tlog('edcore.main loaded');

    function ensureJsonTokenizer() {
      const registered = monaco.languages.getLanguages().some((lang) => lang.id === 'json');
      if (registered) { return; }
      monaco.languages.register({ id: 'json' });
      monaco.languages.setLanguageConfiguration('json', {
        comments: { lineComment: '//', blockComment: ['/*', '*/'] },
        brackets: [['{', '}'], ['[', ']']],
        autoClosingPairs: [
          { open: '{', close: '}' },
          { open: '[', close: ']' },
          { open: '"', close: '"' },
        ],
      });
      monaco.languages.setMonarchTokensProvider('json', {
        defaultToken: '',
        tokenPostfix: '.json',
        tokenizer: {
          root: [
            [/\s+/, 'white'],
            [/\/\/.*$/, 'comment'],
            [/\/\*/, 'comment', '@comment'],
            [/"(?:[^"\\]|\\.)*"(?=\s*:)/, 'string.key.json'],
            [/"(?:[^"\\]|\\.)*"/, 'string.value.json'],
            [/-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/, 'number.json'],
            [/\b(?:true|false|null)\b/, 'keyword.json'],
            [/[{}[\],:]/, 'delimiter.json'],
          ],
          comment: [
            [/[^/*]+/, 'comment'],
            [/\*\//, 'comment', '@pop'],
            [/[/*]/, 'comment'],
          ],
        },
      });
    }

    ensureJsonTokenizer();

    const state = {
      editor: null,
      model: null,
      filePath: null,
      originalContent: '',
      currentContent: '',
      hunks: [],
      groups: [],
      hunkBarWidget: null,
      hunkBarDom: null,
      hunkBarHovered: false,
      repositionRafId: 0,
      decorationIds: [],
      navigationDecorationIds: [],
      navigationHighlightTimer: null,
      viewZoneIds: [],
      barGroupIdx: -1,
      mouseGroupIdx: -1,
      caretGroupIdx: -1,
      caretPlaced: false,
      mousePoint: null,
      ignoredMousePoint: null,
      resolvedGroupIdx: -1,
      toolbarHovered: false,
      didAutoReveal: false,
      currentTheme: null,
      lastConfigJson: '',
      inFlight: false,
      undo: {},
      undoing: false,
      noteGroup: null,
    };

    function getTopLine() {
      const ranges = state.editor && state.editor.getVisibleRanges();
      return ranges && ranges[0] ? ranges[0].startLineNumber : undefined;
    }

    function flushCursor() {
      const pos = state.editor && state.editor.getPosition();
      if (!pos) { return; }
      vscodeApi.postMessage({
        type: 'cursor',
        line: pos.lineNumber,
        column: pos.column,
        topLine: getTopLine(),
      });
    }

    function setInFlight(value) {
      state.inFlight = value;
      document.querySelectorAll('.hunk-btn').forEach((b) => { b.disabled = value; });
      updateHunkCounter();
    }

    /**
     * Summary: Resolves the change block that the counter shows and the hunk actions target.
     * Output: Index into `state.groups`, or -1 when no block is current (shown as 0 / n).
     * Notice: A block under the mouse overrides the block derived from the text caret.
     */
    function currentGroupIdx() {
      return state.mouseGroupIdx !== -1 ? state.mouseGroupIdx : state.caretGroupIdx;
    }

    /**
     * Summary: Recomputes the caret block: the last block starting at or before the caret line.
     * Notice: An unplaced caret has no block. Anchors are clamped to the last line because a deletion at
     * the end of the file anchors one line past it.
     */
    function syncCaretGroup() {
      const pos = state.caretPlaced && state.editor ? state.editor.getPosition() : null;
      const lineCount = state.model ? state.model.getLineCount() : 1;
      let idx = -1;
      if (pos) {
        for (let i = 0; i < state.groups.length; i++) {
          if (Math.min(state.groups[i].anchorLine, lineCount) > pos.lineNumber) { break; }
          idx = i;
        }
      }
      state.caretGroupIdx = idx;
      updateHunkCounter();
    }

    function setMouseGroup(idx) {
      if (idx === state.mouseGroupIdx) { return; }
      state.mouseGroupIdx = idx;
      updateHunkCounter();
    }

    /**
     * Summary: Finds the change block drawn under a viewport point, including its removed lines.
     * Input: `point` holds client coordinates in CSS pixels.
     * Output: Index into `state.groups`, or -1 outside every block or over the minimap and scrollbar.
     * Notice: Uses layout offsets, not Monaco mouse targets, because removed lines are view zones without
     * a line number and the area below the last line reports that last line.
     */
    function findGroupIdxAtPoint(point) {
      const editorDom = state.editor.getDomNode();
      if (!editorDom || !state.model) { return -1; }
      const rect = editorDom.getBoundingClientRect();
      const layout = state.editor.getLayoutInfo();
      const contentRight = rect.right - layout.minimap.minimapWidth - layout.verticalScrollbarWidth;
      if (point.x < rect.left || point.x >= contentRight || point.y < rect.top || point.y >= rect.bottom) {
        return -1;
      }
      const y = point.y - rect.top + state.editor.getScrollTop();
      const lineHeight = state.editor.getOption(monaco.editor.EditorOption.lineHeight);
      const lineCount = state.model.getLineCount();
      for (let i = 0; i < state.groups.length; i++) {
        const g = state.groups[i];
        const top = g.modifiedStart > 0
          ? state.editor.getBottomForLineNumber(Math.min(g.modifiedStart, lineCount))
          : state.editor.getTopForLineNumber(1, true);
        if (y < top) { return -1; }
        const bottom = g.addedCount > 0
          ? state.editor.getBottomForLineNumber(g.endLine)
          : top + g.removedCount * lineHeight;
        if (y < bottom) { return i; }
      }
      return -1;
    }

    function refreshMouseGroup() {
      if (!state.mousePoint || state.toolbarHovered) {
        setMouseGroup(-1);
        return;
      }
      setMouseGroup(state.hunkBarHovered ? state.barGroupIdx : findGroupIdxAtPoint(state.mousePoint));
    }

    function updateHunkCounter() {
      const el = document.getElementById('hunk-counter');
      if (!el) { return; }
      const total = state.groups.length;
      const current = currentGroupIdx();
      el.textContent = (current + 1) + ' / ' + total;
      const prev = document.getElementById('btn-prev-hunk');
      const next = document.getElementById('btn-next-hunk');
      const accHunk = document.getElementById('btn-accept-hunk');
      const rejHunk = document.getElementById('btn-reject-hunk');
      const accFile = document.getElementById('btn-accept-file');
      const rejFile = document.getElementById('btn-reject-file');
      const note = document.getElementById('btn-note-hunk');
      const has = total > 0;
      if (prev) { prev.disabled = !has; }
      if (next) { next.disabled = !has; }
      if (accHunk) { accHunk.disabled = current === -1 || state.inFlight; }
      if (rejHunk) { rejHunk.disabled = current === -1 || state.inFlight; }
      if (accFile) { accFile.disabled = !has || state.inFlight; }
      if (rejFile) { rejFile.disabled = !has || state.inFlight; }
      if (note) { note.disabled = current === -1; }
      updateUndoButton('btn-undo-hunk', state.undo.block, 'Undo last change block in ');
      updateUndoButton('btn-undo-file', state.undo.file, 'Undo last review of ');
    }

    function updateUndoButton(id, label, prefix) {
      const button = document.getElementById(id);
      if (!button) { return; }
      button.disabled = !label || state.inFlight;
      button.title = label ? prefix + label : 'Nothing to undo';
    }

    const container = document.getElementById('container');
    let suppressEditEvent = false;
    let editDebounce = null;
    let cursorDebounce = null;

    function editorOptionsFromConfig(cfg) {
      if (!cfg) {
        return {
          minimap: { enabled: false },
        };
      }
      return {
        fontFamily: cfg.fontFamily,
        fontSize: cfg.fontSize,
        lineHeight: cfg.lineHeight || undefined,
        tabSize: cfg.tabSize,
        insertSpaces: cfg.insertSpaces,
        wordWrap: cfg.wordWrap,
        renderWhitespace: cfg.renderWhitespace,
        minimap: { enabled: Boolean(cfg.minimapEnabled) },
      };
    }

    function ensureEditor(initialMsg) {
      if (state.editor) { return false; }
      tlog('before createEditor');
      state.model = monaco.editor.createModel(state.currentContent, initialMsg.language);
      const opts = Object.assign({
        model: state.model,
        readOnly: false,
        automaticLayout: true,
        glyphMargin: false,
        scrollBeyondLastLine: false,
        renderOverviewRuler: true,
      }, editorOptionsFromConfig(initialMsg.editorConfig));
      if (initialMsg.theme) {
        opts.theme = initialMsg.theme;
        state.currentTheme = initialMsg.theme;
      }
      state.lastConfigJson = initialMsg.editorConfig ? JSON.stringify(initialMsg.editorConfig) : '';
      state.editor = monaco.editor.create(container, opts);
      tlog('createEditor done');

      state.editor.onDidChangeModelContent(() => {
        if (suppressEditEvent) { return; }
        const value = state.model ? state.model.getValue() : '';
        state.currentContent = value;
        if (editDebounce) { clearTimeout(editDebounce); }
        editDebounce = setTimeout(() => {
          editDebounce = null;
          vscodeApi.postMessage({ type: 'editModified', newCurrent: value });
        }, 200);
      });

      state.editor.onDidChangeCursorPosition((e) => {
        if (cursorDebounce) { clearTimeout(cursorDebounce); }
        cursorDebounce = setTimeout(() => {
          cursorDebounce = null;
          vscodeApi.postMessage({
            type: 'cursor',
            line: e.position.lineNumber,
            column: e.position.column,
            topLine: getTopLine(),
          });
        }, 150);
      });

      state.editor.onDidScrollChange(() => {
        scheduleRepositionVisibleBar();
        refreshMouseGroup();
      });
      state.editor.onDidLayoutChange(() => scheduleRepositionVisibleBar());
      state.editor.onMouseMove((e) => {
        const point = { x: e.event.browserEvent.clientX, y: e.event.browserEvent.clientY };
        const ignored = state.ignoredMousePoint;
        if (ignored && ignored.x === point.x && ignored.y === point.y) { return; }
        state.ignoredMousePoint = null;
        state.mousePoint = point;
        refreshMouseGroup();
        if (state.mouseGroupIdx !== -1) {
          setBarGroup(state.mouseGroupIdx);
          return;
        }
        const line = e.target && e.target.position && e.target.position.lineNumber;
        if (!line) { return; }
        const idx = findGroupIdxAtLine(line);
        if (idx !== -1) { setBarGroup(idx); }
      });
      state.editor.onMouseLeave(() => {
        state.mousePoint = null;
        setMouseGroup(-1);
        if (!state.hunkBarHovered) { updateBarGroupFromCursor(); }
      });
      state.editor.onDidChangeCursorPosition(() => {
        syncCaretGroup();
        updateBarGroupFromCursor();
      });
      state.editor.onDidFocusEditorText(() => {
        if (state.caretPlaced) { return; }
        state.caretPlaced = true;
        syncCaretGroup();
      });

      initHunkBarWidget();
      registerActions();
      return true;
    }

    const toolbar = document.getElementById('toolbar');
    if (toolbar) {
      toolbar.addEventListener('pointerenter', () => {
        state.toolbarHovered = true;
        state.mousePoint = null;
        setMouseGroup(-1);
        setBarGroup(-1);
      });
      toolbar.addEventListener('pointerleave', () => {
        state.toolbarHovered = false;
      });
      toolbar.addEventListener('pointerdown', (e) => { e.stopPropagation(); });
    }

    dispatchMessage = function handleMessage(msg) {
      switch (msg.type) {
        case 'set': applySet(msg); return;
        case 'nav': applyNav(msg.nav); return;
        case 'reviewNoteResult': if (msg.sent) { closeNote(false); } return;
        case 'theme-change': applyTheme(msg.theme); return;
        case 'config-change':
          applyConfig(msg.editorConfig);
          if (state.editor && state.hunks.length > 0) { renderDiffDecorations(); }
          return;
      }
    };

    monacoReady = true;
    if (window.__INITIAL_SET__) {
      const initialSet = window.__INITIAL_SET__;
      window.__INITIAL_SET__ = null;
      applySet(initialSet);
    }
    while (pendingMessages.length > 0) {
      dispatchMessage(pendingMessages.shift());
    }

    tlog('post ready to extension');
    vscodeApi.postMessage({ type: 'ready' });

    function applySet(msg) {
      tlog('applySet received hunks=' + (msg.hunks ? msg.hunks.length : 0));
      const isSameFile = state.filePath === msg.filePath;
      const previousGroups = state.groups;
      state.filePath = msg.filePath;
      state.originalContent = msg.originalContent || '';
      state.currentContent = msg.currentContent || '';
      state.hunks = msg.hunks || [];
      state.groups = buildGroups(state.hunks);

      document.getElementById('toolbar-file').textContent = msg.filePath;
      applyNav(msg.nav);
      if (skeleton && skeleton.isConnected) { skeleton.remove(); }

      suppressEditEvent = true;
      try {
        const created = ensureEditor(msg);
        if (created) {
          state.didAutoReveal = false;
        } else {
          if (msg.theme && msg.theme !== state.currentTheme) {
            applyTheme(msg.theme);
          }
          if (msg.editorConfig) {
            applyConfig(msg.editorConfig);
          }
          if (!state.model || !isSameFile) {
            if (state.model) { state.model.dispose(); }
            state.model = monaco.editor.createModel(state.currentContent, msg.language);
            state.caretPlaced = false;
            state.editor.setModel(state.model);
            state.didAutoReveal = false;
          } else if (state.model.getValue() !== state.currentContent) {
            const caret = state.caretPlaced ? state.editor.getPosition() : null;
            state.model.setValue(state.currentContent);
            if (caret) { state.editor.setPosition(caret); }
          }
        }
      } finally {
        suppressEditEvent = false;
      }

      renderDiffDecorations();
      renderGroupWidgets();
      maybeAutoReveal();
      advanceAfterResolve();
      focusRestoredGroup(previousGroups);
      tlog('applySet render done');
      setInFlight(false);
    }

    function applyNav(nav) {
      if (!nav) { return; }
      const counter = document.getElementById('file-counter');
      const prev = document.getElementById('btn-prev-file');
      const next = document.getElementById('btn-next-file');
      counter.textContent = nav.currentIdx + ' / ' + nav.total;
      const multi = nav.total > 1;
      prev.disabled = !multi;
      next.disabled = !multi;
      state.undo = nav.undo || {};
      updateHunkCounter();
    }

    function applyTheme(theme) {
      if (!theme || theme === state.currentTheme) { return; }
      state.currentTheme = theme;
      if (state.editor) { monaco.editor.setTheme(theme); }
    }

    function applyConfig(cfg) {
      if (!cfg) { return; }
      const json = JSON.stringify(cfg);
      if (json === state.lastConfigJson) { return; }
      state.lastConfigJson = json;
      if (state.editor) { state.editor.updateOptions(editorOptionsFromConfig(cfg)); }
    }

    function renderDiffDecorations() {
      const addedOptions = {
        isWholeLine: true,
        className: 'diff-added-line',
        linesDecorationsClassName: 'diff-added-gutter',
        overviewRuler: {
          color: 'rgba(46, 160, 67, 0.7)',
          position: monaco.editor.OverviewRulerLane.Center,
        },
      };
      const decorations = [];
      for (const hunk of state.hunks) {
        if (!hunk.addedLines || hunk.addedLines.length === 0) { continue; }
        let runStart = hunk.addedLines[0].modifiedLineIndex + 1;
        let runEnd = runStart;
        for (let i = 1; i < hunk.addedLines.length; i++) {
          const line = hunk.addedLines[i].modifiedLineIndex + 1;
          if (line === runEnd + 1) {
            runEnd = line;
          } else {
            decorations.push({ range: new monaco.Range(runStart, 1, runEnd, 1), options: addedOptions });
            runStart = line;
            runEnd = line;
          }
        }
        decorations.push({ range: new monaco.Range(runStart, 1, runEnd, 1), options: addedOptions });
      }
      state.decorationIds = state.editor.deltaDecorations(state.decorationIds, decorations);

      state.editor.changeViewZones((accessor) => {
        for (const id of state.viewZoneIds) { accessor.removeZone(id); }
        state.viewZoneIds = [];
        const fontInfo = state.editor.getOption(monaco.editor.EditorOption.fontInfo);
        const model = state.editor.getModel();
        const tabSize = model ? model.getOptions().tabSize : 4;

        for (const hunk of state.hunks) {
          if (hunk.removedLines.length === 0) { continue; }
          const dom = document.createElement('div');
          dom.className = 'diff-removed-zone';
          if (fontInfo) {
            dom.style.lineHeight = fontInfo.lineHeight + 'px';
            dom.style.fontSize = fontInfo.fontSize + 'px';
            dom.style.fontFamily = fontInfo.fontFamily;
          }
          dom.style.tabSize = String(tabSize);
          dom.textContent = hunk.removedLines.map((r) => r.text).join('\n');
          const after = Math.max(0, hunk.modifiedStart);
          const id = accessor.addZone({
            afterLineNumber: after,
            heightInLines: hunk.removedLines.length,
            domNode: dom,
          });
          state.viewZoneIds.push(id);
        }
      });
    }

    function buildGroups(hunks) {
      const groups = [];
      let cur = null;
      for (const h of hunks) {
        const sameBlock = cur
          && cur.groupId === h.groupId
          && !(h.removedLines.length > 0 && cur.addedTexts.length > 0);
        if (!sameBlock) {
          cur = {
            groupId: h.groupId,
            hunks: [h],
            originalStart: h.originalStart,
            modifiedStart: h.modifiedStart,
            removedTexts: h.removedLines.map(r => r.text),
            addedTexts: h.addedLines.map(a => a.text),
          };
          groups.push(cur);
        } else {
          cur.hunks.push(h);
          for (const r of h.removedLines) { cur.removedTexts.push(r.text); }
          for (const a of h.addedLines) { cur.addedTexts.push(a.text); }
        }
      }
      for (const g of groups) {
        g.removedCount = g.removedTexts.length;
        g.addedCount = g.addedTexts.length;
        g.anchorLine = Math.max(1, g.modifiedStart + 1);
        if (g.addedCount > 0) {
          g.startLine = g.modifiedStart + 1;
          g.endLine = g.modifiedStart + g.addedCount;
        } else {
          g.startLine = g.modifiedStart;
          g.endLine = Math.max(1, g.modifiedStart + 1);
        }
      }
      return groups;
    }

    document.getElementById('btn-accept-hunk').addEventListener('click', () => {
      const idx = currentGroupIdx();
      if (idx < 0 || !state.groups[idx]) { return; }
      acceptGroup(state.groups[idx]);
    });
    document.getElementById('btn-reject-hunk').addEventListener('click', () => {
      const idx = currentGroupIdx();
      if (idx < 0 || !state.groups[idx]) { return; }
      rejectGroup(state.groups[idx]);
    });
    document.getElementById('btn-accept-file').addEventListener('click', () => {
      if (state.inFlight) { return; }
      setInFlight(true);
      flushCursor();
      vscodeApi.postMessage({ type: 'acceptAll' });
    });
    document.getElementById('btn-reject-file').addEventListener('click', () => {
      if (state.inFlight) { return; }
      setInFlight(true);
      flushCursor();
      vscodeApi.postMessage({ type: 'rejectAll' });
    });
    document.getElementById('btn-undo-hunk').addEventListener('click', () => requestUndo('undoBlock'));
    document.getElementById('btn-undo-file').addEventListener('click', () => requestUndo('undoFile'));
    document.getElementById('btn-note-hunk').addEventListener('click', () => {
      openNote(state.groups[currentGroupIdx()]);
    });

    const noteBox = document.getElementById('note-box');
    const noteText = document.getElementById('note-text');
    noteBox.addEventListener('pointerdown', (e) => { e.stopPropagation(); });
    noteText.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.isComposing || e.keyCode === IME_KEY_CODE) { return; }
      if (e.key === 'Escape') {
        e.preventDefault();
        closeNote(true);
      } else if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        sendNote();
      }
    });

    document.getElementById('btn-prev-hunk').addEventListener('click', () => {
      gotoHunk(-1);
    });
    document.getElementById('btn-next-hunk').addEventListener('click', () => {
      gotoHunk(+1);
    });
    document.getElementById('btn-next-file').addEventListener('click', () => {
      setBarGroup(-1);
      vscodeApi.postMessage({ type: 'nextFile' });
    });
    document.getElementById('btn-prev-file').addEventListener('click', () => {
      setBarGroup(-1);
      vscodeApi.postMessage({ type: 'prevFile' });
    });

    function initHunkBarWidget() {
      if (state.hunkBarWidget || !state.editor) { return; }
      const dom = makeGroupBar();
      const widget = {
        getId: () => 'code-checkex.hunkBar',
        getDomNode: () => dom,
        getPosition: () => null,
      };
      state.hunkBarDom = dom;
      state.hunkBarWidget = widget;
      state.editor.addOverlayWidget(widget);
    }

    function renderGroupWidgets() {
      state.barGroupIdx = -1;
      state.hunkBarHovered = false;
      if (state.hunkBarDom) {
        state.hunkBarDom.classList.remove('visible');
      }
      syncCaretGroup();
      updateBarGroupFromCursor();
      refreshMouseGroup();
    }

    function scheduleRepositionVisibleBar() {
      if (state.barGroupIdx < 0 || !state.hunkBarDom) { return; }
      if (state.repositionRafId) { return; }
      const raf = typeof requestAnimationFrame === 'function' ? requestAnimationFrame : (fn) => setTimeout(fn, 0);
      state.repositionRafId = raf(() => {
        state.repositionRafId = 0;
        repositionVisibleBar();
      });
    }

    function repositionVisibleBar() {
      const group = state.groups[state.barGroupIdx];
      const dom = state.hunkBarDom;
      if (!group || !dom || !state.editor) { return; }

      const layout = state.editor.getLayoutInfo();
      const minimapW = (layout && layout.minimap && layout.minimap.minimapWidth) || 0;
      const scrollbarW = (layout && layout.verticalScrollbarWidth) || 0;
      const rawTop = state.editor.getBottomForLineNumber(group.endLine) - state.editor.getScrollTop();
      const rightPx = (minimapW + scrollbarW + 8) + 'px';

      dom.style.top = rawTop + 'px';
      dom.style.right = rightPx;

      const toolbarEl = document.getElementById('toolbar');
      const editorDom = state.editor.getDomNode();
      if (!toolbarEl || !editorDom) { return; }
      const barRect = dom.getBoundingClientRect();
      const toolbarRect = toolbarEl.getBoundingClientRect();
      const overlaps = barRect.left < toolbarRect.right
        && barRect.right > toolbarRect.left
        && barRect.top < toolbarRect.bottom
        && barRect.bottom > toolbarRect.top;
      if (!overlaps) { return; }

      const editorRect = editorDom.getBoundingClientRect();
      const topAboveToolbar = toolbarRect.top - barRect.height - 6;
      if (topAboveToolbar < editorRect.top + 4) {
        setBarGroup(-1);
        return;
      }
      dom.style.top = (topAboveToolbar - editorRect.top) + 'px';
    }

    function maybeAutoReveal() {
      if (state.didAutoReveal || state.groups.length === 0) { return; }
      state.didAutoReveal = true;
      state.editor.revealLineInCenter(state.groups[0].anchorLine);
    }

    function findGroupIdxAtLine(line) {
      if (!line || line < 1) { return -1; }
      for (let i = 0; i < state.groups.length; i++) {
        const g = state.groups[i];
        if (line >= g.startLine && line <= g.endLine) { return i; }
        if (g.addedCount === 0 && g.removedCount > 0 && line === g.anchorLine) { return i; }
      }
      return -1;
    }

    function setBarGroup(idx) {
      if (state.toolbarHovered && idx !== -1) { return; }
      const nextIdx = (idx >= 0 && idx < state.groups.length) ? idx : -1;
      if (nextIdx === state.barGroupIdx) { return; }
      state.barGroupIdx = nextIdx;
      if (state.hunkBarDom) {
        if (nextIdx !== -1) {
          state.hunkBarDom.classList.add('visible');
          scheduleRepositionVisibleBar();
        } else {
          state.hunkBarDom.classList.remove('visible');
        }
      }
    }

    function updateBarGroupFromCursor() {
      const pos = state.caretPlaced && state.editor ? state.editor.getPosition() : null;
      setBarGroup(pos ? findGroupIdxAtLine(pos.lineNumber) : -1);
    }

    function makeGroupBar() {
      const node = document.createElement('div');
      node.className = 'hunk-bar';
      node.addEventListener('mouseenter', () => { state.hunkBarHovered = true; });
      node.addEventListener('mouseleave', () => { state.hunkBarHovered = false; });

      const acceptBtn = document.createElement('button');
      acceptBtn.className = 'hunk-btn accept';
      acceptBtn.textContent = 'Accept';
      acceptBtn.title = 'Accept this change block (Ctrl+Y)';
      acceptBtn.addEventListener('mousedown', (e) => { e.stopPropagation(); });
      acceptBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        const group = state.groups[state.barGroupIdx];
        if (group) { acceptGroup(group); }
      });

      const rejectBtn = document.createElement('button');
      rejectBtn.className = 'hunk-btn reject';
      rejectBtn.textContent = 'Reject';
      rejectBtn.title = 'Reject this change block (Ctrl+N)';
      rejectBtn.addEventListener('mousedown', (e) => { e.stopPropagation(); });
      rejectBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        const group = state.groups[state.barGroupIdx];
        if (group) { rejectGroup(group); }
      });

      const noteBtn = document.createElement('button');
      noteBtn.className = 'hunk-btn note';
      noteBtn.textContent = 'Note';
      noteBtn.title = 'Send a note about this change block to the agent';
      noteBtn.addEventListener('mousedown', (e) => { e.stopPropagation(); });
      noteBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        openNote(state.groups[state.barGroupIdx]);
      });

      node.appendChild(acceptBtn);
      node.appendChild(rejectBtn);
      node.appendChild(noteBtn);
      return node;
    }

    function acceptGroup(group) {
      if (state.inFlight) { return; }
      const { newOriginal, newCurrent } = applyAccept(group);
      state.resolvedGroupIdx = state.groups.indexOf(group);
      setInFlight(true);
      flushCursor();
      vscodeApi.postMessage({ type: 'acceptHunk', newOriginal, newCurrent });
    }

    function rejectGroup(group) {
      if (state.inFlight) { return; }
      const { newOriginal, newCurrent } = applyReject(group);
      state.resolvedGroupIdx = state.groups.indexOf(group);
      setInFlight(true);
      flushCursor();
      vscodeApi.postMessage({ type: 'rejectHunk', newOriginal, newCurrent });
    }

    function requestUndo(type) {
      if (state.inFlight) { return; }
      state.undoing = true;
      setInFlight(true);
      flushCursor();
      vscodeApi.postMessage({ type });
    }

    /**
     * Summary: After an undo, moves to the first block that was not there before.
     * Input: `previousGroups` holds the blocks shown before the undo.
     * Notice: Does nothing when the undo restored another file, since this one did not change.
     */
    function focusRestoredGroup(previousGroups) {
      if (!state.undoing) { return; }
      state.undoing = false;
      const signature = (g) => g ? JSON.stringify([g.removedTexts, g.addedTexts]) : '';
      const idx = state.groups.findIndex((g, i) => signature(g) !== signature(previousGroups[i]));
      if (idx === -1) { return; }
      state.editor.revealLineInCenterIfOutsideViewport(state.groups[idx].anchorLine);
      focusGroup(idx);
    }

    function openNote(group) {
      if (!group) { return; }
      state.noteGroup = group;
      const name = state.filePath.split(/[\\/]/).pop();
      const range = noteRange(group);
      document.getElementById('note-target').textContent = name + ':' + range.startLine
        + (range.endLine > range.startLine ? '-' + range.endLine : '');
      noteBox.hidden = false;
      noteText.focus();
    }

    /** Notice: A sent note leaves focus alone, or the next Enter would edit this file instead of the prompt. */
    function closeNote(focusEditor) {
      noteText.blur();
      noteBox.hidden = true;
      noteText.value = '';
      state.noteGroup = null;
      if (focusEditor) { state.editor.focus(); }
    }

    function sendNote() {
      const note = noteText.value.trim();
      const group = state.noteGroup;
      if (!note || !group) { return; }
      vscodeApi.postMessage(Object.assign({
        type: 'reviewNote',
        note,
        removed: group.removedTexts,
        added: group.addedTexts,
      }, noteRange(group)));
    }

    /** Summary: Lines a note refers to; a pure deletion points at the line it was removed after. */
    function noteRange(group) {
      const startLine = Math.max(1, group.startLine);
      return { startLine, endLine: group.addedCount > 0 ? group.endLine : startLine };
    }

    function registerActions() {
      state.editor.addAction({
        id: 'code-checkex.acceptCurrentHunk',
        label: 'Code Checkex: Accept Current Hunk',
        keybindings: [monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyY],
        run: () => {
          const g = state.groups[currentGroupIdx()];
          if (g) { acceptGroup(g); }
        },
      });
      state.editor.addAction({
        id: 'code-checkex.rejectCurrentHunk',
        label: 'Code Checkex: Reject Current Hunk',
        keybindings: [monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyN],
        run: () => {
          const g = state.groups[currentGroupIdx()];
          if (g) { rejectGroup(g); }
        },
      });
      state.editor.addAction({
        id: 'code-checkex.nextHunk',
        label: 'Code Checkex: Next Hunk',
        keybindings: [monaco.KeyCode.F7],
        run: () => gotoHunk(+1),
      });
      state.editor.addAction({
        id: 'code-checkex.prevHunk',
        label: 'Code Checkex: Previous Hunk',
        keybindings: [monaco.KeyMod.Shift | monaco.KeyCode.F7],
        run: () => gotoHunk(-1),
      });
      state.editor.addAction({
        id: 'code-checkex.nextFile',
        label: 'Code Checkex: Next File',
        keybindings: [monaco.KeyMod.Alt | monaco.KeyCode.KeyL],
        run: () => vscodeApi.postMessage({ type: 'nextFile' }),
      });
      state.editor.addAction({
        id: 'code-checkex.prevFile',
        label: 'Code Checkex: Previous File',
        keybindings: [monaco.KeyMod.Alt | monaco.KeyCode.KeyH],
        run: () => vscodeApi.postMessage({ type: 'prevFile' }),
      });
      state.editor.addAction({
        id: 'code-checkex.acceptAll',
        label: 'Code Checkex: Accept All Hunks',
        keybindings: [monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyY],
        run: () => {
          if (state.inFlight) { return; }
          setInFlight(true);
          flushCursor();
          vscodeApi.postMessage({ type: 'acceptAll' });
        },
      });
      state.editor.addAction({
        id: 'code-checkex.save',
        label: 'Code Checkex: Save',
        keybindings: [monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS],
        run: () => vscodeApi.postMessage({ type: 'save' }),
      });
      state.editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyZ, () => {
        vscodeApi.postMessage({ type: 'undo' });
      });
      state.editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyZ, () => {
        vscodeApi.postMessage({ type: 'redo' });
      });
    }

    /**
     * Summary: Moves the caret to the block after or before the current one, wrapping at both ends.
     * Input: `direction` is +1 for next and -1 for previous.
     */
    function gotoHunk(direction) {
      const total = state.groups.length;
      if (total === 0) { return; }
      const current = currentGroupIdx();
      const targetIdx = direction > 0
        ? (current + 1) % total
        : (current <= 0 ? total - 1 : current - 1);
      state.editor.revealLineInCenter(state.groups[targetIdx].anchorLine);
      focusGroup(targetIdx);
    }

    /**
     * Summary: After a block was accepted or rejected, moves on to the block that took its place.
     * Notice: Later blocks shift down by one, so the resolved index already names the next block; it wraps
     * to the first block after the last one. The view scrolls only when the target is off screen.
     */
    function advanceAfterResolve() {
      const resolved = state.resolvedGroupIdx;
      state.resolvedGroupIdx = -1;
      if (resolved === -1 || state.groups.length === 0) { return; }
      const targetIdx = resolved < state.groups.length ? resolved : 0;
      state.editor.revealLineInCenterIfOutsideViewport(state.groups[targetIdx].anchorLine);
      focusGroup(targetIdx);
    }

    /**
     * Summary: Places the caret on a block, makes it current, and flashes it.
     * Input: `targetIdx` is an index into `state.groups`.
     * Notice: The target index is stored explicitly because clamped blocks at the end of the file can share
     * a caret line. The resting mouse position is ignored until the mouse really moves, since browsers
     * replay a mouse move after scrolling.
     */
    function focusGroup(targetIdx) {
      const target = state.groups[targetIdx];
      if (target) {
        state.ignoredMousePoint = state.mousePoint || state.ignoredMousePoint;
        state.mousePoint = null;
        setMouseGroup(-1);
        state.caretPlaced = true;
        state.editor.setPosition({ lineNumber: target.anchorLine, column: 1 });
        state.caretGroupIdx = targetIdx;
        updateHunkCounter();
        setBarGroup(targetIdx);
        if (state.navigationHighlightTimer) { clearTimeout(state.navigationHighlightTimer); }
        state.navigationDecorationIds = state.editor.deltaDecorations(
          state.navigationDecorationIds,
          [{
            range: new monaco.Range(Math.max(1, target.startLine), 1, Math.max(1, target.endLine), 1),
            options: {
              isWholeLine: true,
              className: 'diff-navigation-highlight',
            },
          }],
        );
        state.navigationHighlightTimer = setTimeout(() => {
          state.navigationHighlightTimer = null;
          state.navigationDecorationIds = state.editor.deltaDecorations(state.navigationDecorationIds, []);
        }, 500);
      }
    }

    function applyAccept(group) {
      const origLines = state.originalContent.split('\n');
      const newOriginal = origLines
        .slice(0, group.originalStart)
        .concat(group.addedTexts, origLines.slice(group.originalStart + group.removedCount))
        .join('\n');
      return { newOriginal, newCurrent: state.currentContent };
    }

    function applyReject(group) {
      const modLines = state.currentContent.split('\n');
      const newCurrent = modLines
        .slice(0, group.modifiedStart)
        .concat(group.removedTexts, modLines.slice(group.modifiedStart + group.addedCount))
        .join('\n');
      return { newOriginal: state.originalContent, newCurrent };
    }
  }, function (err) {
    console.error('[code-checkex] failed to load Monaco:', err);
    if (skeleton) {
      skeleton.classList.add('failed');
      skeleton.querySelector('.sk-error').hidden = false;
    }
  });
})();
