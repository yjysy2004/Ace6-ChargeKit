/* cvchg WebUI 充电高级参数 (adv_info)、硬件侦察 (recon) 与运行日志弹层 */
(function (root) {
  "use strict";

  var C = root.CVCHG.constants;
  var P = root.CVCHG.parsers;
  var state = root.CVCHG.state;
  var B = root.CVCHG.bridge;
  var U = root.CVCHG.ui;
  var $ = U.$;

  var reconLoading = false;
  var reconTimer = null;
  var advLoading = false;
  var advPendingReload = false;
  var advLastProtoKey = "";
  var advLastSessionKey = "";
  var advLoadedStatusSig = "";
  var advInfoData = null;

  async function loadLogs() {
    var res = await B.execAsync(B.sh("logs 120"));
    var kv = P.parseKV(res.out);
    if (!P.isCmdOk(res, kv)) {
      if (B.hasKsu()) U.toast(P.formatCmdError(res, kv, "读取日志失败", state.status));
      return false;
    }
    state.rawLogs = kv._BODY || "(暂无日志)";
    renderLogs();
    return true;
  }

  function renderLogs() {
    var res = P.filterLogLines(state.rawLogs, state.logFilter);
    if ($("logPre")) {
      $("logPre").textContent = res.filtered.length ? res.filtered.join("\n") : "(当前过滤条件下无日志)";
    }
    var meta = $("logEntryMeta");
    if (meta) {
      meta.textContent = res.totalLines ? (res.totalLines + " 行") : "cvchg.log";
    }
  }

  async function loadRecon(force, silent) {
    if (state.reconLoaded && !force && state.reconText) {
      var cachedPre = $("reconPre");
      if (cachedPre && cachedPre.textContent !== state.reconText) cachedPre.textContent = state.reconText;
      return true;
    }
    if (reconLoading) return false;
    reconLoading = true;
    var pre = $("reconPre");
    if (!silent && pre && !state.reconText) pre.textContent = "正在只读采集硬件与内核信息…";
    try {
      var res = await B.execAsync(B.binCmd("recon"));
      if (res && res.code === 0 && res.out) {
        state.reconText = String(res.out).trim();
        state.reconLoaded = true;
        if (pre) pre.textContent = state.reconText;
        return true;
      }
      var errMsg = (res && (res.err || res.out)) || "未能读取硬件侦察报告（需在 KernelSU WebUI 环境运行）";
      if (!silent && pre && !state.reconText) pre.textContent = errMsg;
      if (!silent && B.hasKsu()) U.toast("硬件侦察读取失败");
      return false;
    } finally {
      reconLoading = false;
    }
  }

  function isReconLoading() {
    return reconLoading;
  }

  function syncAdvCardPlaceholder(d) {
    if (!d) return;
    if (d.WIRED_ONLINE === "1") {
      var parts = [];
      var pName = C.PROTO_MAP[d.CHARGE_TYPE];
      if (pName && d.CHARGE_TYPE !== "0") parts.push(pName);
      var livePw = P.num(d.ADAPTER_POWER, 0);
      if (livePw > 0) parts.push(P.fmtMwToW(livePw));
      U.setText("advCardSummary", parts.length ? (parts.join(" · ") + " · 读取中…") : "正在读取当前会话参数…");
      U.setText("advCardMeta", "读取中");
    } else {
      U.setText("advCardSummary", "协议 · 适配器 · EMark · PDO · 路径阻抗");
      U.setText("advCardMeta", "未插电");
    }
  }

  function maybeSyncAdvInfo(force, statusObj) {
    var d = statusObj || state.status;
    var curKey = P.advStatusKey(d);
    if (!curKey && !force) return;
    if (!force && curKey === advLastProtoKey) return;
    if (advLoading) {
      advPendingReload = true;
      return;
    }
    advLastProtoKey = curKey;
    loadAdvInfo(false, false, d);
  }

  function syncAdvFromStatus(d) {
    var sessKey = P.advSessionKey(d);
    var pKey = P.advStatusKey(d);
    if (sessKey !== advLastSessionKey) {
      advLastSessionKey = sessKey;
      advInfoData = null;
      advLoadedStatusSig = "";
      syncAdvCardPlaceholder(d);
    }
    if ((state.tab === "overview" || U.isMaskOpen("advBackdrop")) && pKey !== advLastProtoKey) {
      maybeSyncAdvInfo(false, d);
    }
  }

  function makeAdvKvGrid(items) {
    var grid = document.createElement("div");
    grid.className = "kv-grid";
    for (var i = 0; i < items.length; i++) {
      var cell = document.createElement("div");
      cell.className = "kv-cell" + (items[i][2] ? " kv-span" : "");
      var k = document.createElement("span");
      k.textContent = items[i][0];
      var v = document.createElement("b");
      v.textContent = items[i][1] || "—";
      cell.appendChild(k);
      cell.appendChild(v);
      grid.appendChild(cell);
    }
    return grid;
  }

  function makeAdvSecTitle(text) {
    var el = document.createElement("div");
    el.className = "adv-sec-title";
    el.textContent = text;
    return el;
  }

  function makeAdvListBox(lines) {
    var box = document.createElement("div");
    box.className = "adv-list-box";
    if (!lines || !lines.length) {
      box.textContent = "当前会话暂无记录";
      return box;
    }
    for (var i = 0; i < lines.length; i++) {
      var row = document.createElement("div");
      row.textContent = lines[i];
      box.appendChild(row);
    }
    return box;
  }

  function updateAdvCardSummary(kv) {
    if (!kv) return;
    var parts = [];
    if (kv.ADAPTER_T && kv.ADAPTER_T !== "dcp") parts.push(P.fmtAdvAdapterLabel(kv.ADAPTER_T));
    else if (kv.USB_REAL_TYPE) parts.push(kv.USB_REAL_TYPE);
    else if (kv.ONLINE === "1") parts.push(C.PROTO_MAP[kv.CHARGE_TYPE] || "已连接");
    var adpPw = P.resolveAdvPowerMw(kv);
    if (adpPw > 0) parts.push(P.fmtMwToW(adpPw));
    if (kv.EMARK_CABLE_TYPE) {
      parts.push("EMark " + kv.EMARK_CABLE_TYPE + (P.num(kv.EMARK_CURR_MAX_MA, 0) > 0 ? " " + (P.num(kv.EMARK_CURR_MAX_MA, 0) / 1000).toFixed(1).replace(/\.0$/, "") + "A" : ""));
    } else if (P.num(kv.EMARK_POWER_MW, 0) > 0) {
      parts.push("EMark " + P.fmtMwToW(kv.EMARK_POWER_MW));
    }
    if (kv.MOS_R_MOHM) parts.push("MOS " + kv.MOS_R_MOHM + "mΩ");
    else if (kv.INPUT_R_MOHM) parts.push("路径 " + kv.INPUT_R_MOHM + "mΩ");
    U.setText("advCardSummary", parts.length ? parts.join(" · ") : "协议 · 适配器 · EMark · PDO · 路径阻抗");
    U.setText("advCardMeta", kv.CAPTURED === "1" ? "已采集" : (kv.ONLINE === "1" ? "仅节点" : "未插电"));
  }

  function renderAdvSheet(kv) {
    var body = $("advSheetBody");
    if (!body) return;
    var badge = $("advCaptureBadge");
    if (badge) {
      if (kv.CAPTURED === "1") {
        badge.className = "mini-tag green";
        badge.textContent = "已捕获握手日志";
      } else if (kv.ONLINE === "1") {
        badge.className = "mini-tag gray";
        badge.textContent = "未捕获握手日志";
      } else {
        badge.className = "mini-tag gray";
        badge.textContent = "未接入电源";
      }
    }
    var subText;
    if (kv.CAPTURED === "1") {
      var ktMs = P.num(kv.PLUG_KTIME_MS, 0);
      var ktLabel = ktMs > 0 ? ("ktime " + (ktMs / 1000).toFixed(1) + "s") : "冷启全窗匹配";
      subText = "会话 ID " + (kv.SESSION_ID || "—") + " · " + ktLabel + " · 含实时节点";
    } else if (kv.ONLINE === "1") {
      subText = "可点「重新采集」尝试读取本次会话 dmesg";
    } else {
      subText = "插上充电器后自动采集（部分节点含未插线内核残留）";
    }
    U.setText("advSheetSub", subText);

    var isOnline = kv.ONLINE === "1";
    var ctZero = !kv.CHARGE_TYPE || kv.CHARGE_TYPE === "0";
    var isVooc = kv.CHARGE_TYPE === "13" || kv.CHARGE_TYPE === "14" || (ctZero && kv.ADAPTER_T && kv.ADAPTER_T.indexOf("vooc") >= 0);
    var isUfcs = kv.CHARGE_TYPE === "15" || (ctZero && kv.ADAPTER_T && kv.ADAPTER_T.indexOf("ufcs") === 0);
    var isPps = kv.CHARGE_TYPE === "8" || (ctZero && kv.ADAPTER_T === "pps");
    var frag = document.createDocumentFragment();
    var pMap = C.PROTO_MAP[kv.CHARGE_TYPE] || ("type=" + (kv.CHARGE_TYPE || "0"));
    var protoItems = [
      ["实时协议", pMap + (kv.USB_REAL_TYPE ? " (" + kv.USB_REAL_TYPE + ")" : "")],
      ["protocol / fast", (kv.PROTOCOL_TYPE || "—") + " / " + (kv.FAST_CHG_TYPE || "—")],
      ["VBUS / IBAT", (kv.VBUS_MV || "0") + " mV / " + (kv.IBAT_RAW_MA || "0") + " mA"],
      ["CPA / 实时协议功率", P.fmtMwToW(kv.LIVE_CPA_POWER_MW) + " / " + P.fmtMwToW(kv.LIVE_PPS_POWER_MW)]
    ];
    frag.appendChild(makeAdvSecTitle("协议与实时供电"));
    frag.appendChild(makeAdvKvGrid(protoItems));

    // Only fall back to battery_log VOOC columns during a live VOOC/SVOOC session (prevents stale 0x69 bleed into PPS/PD).
    var adpId = kv.ADAPTER_ID || ((isOnline && isVooc && kv.BLOG_ADAPTER_ID) ? kv.BLOG_ADAPTER_ID : "—");
    var sid = kv.CUR_SID || ((isOnline && isVooc && kv.BLOG_VOOC_SID) ? kv.BLOG_VOOC_SID : "—");
    var matchTxt = kv.MATCH_POWER === "1" ? "是 (原厂匹配)" : (kv.MATCH_POWER === "0" ? "否 (非匹配/三方)" : "—");
    frag.appendChild(makeAdvSecTitle("适配器信息"));
    var livePw = P.num(kv.LIVE_ADAPTER_POWER_MW, 0);
    var capPw = P.num(kv.ADAPTER_POWER_MW, 0);
    var pwTxt = P.fmtMwToW(P.resolveAdvPowerMw(kv));
    if (isOnline && livePw > 0 && capPw > livePw) {
      pwTxt += " (握手曾报 " + P.fmtMwToW(capPw) + ")";
    }
    frag.appendChild(makeAdvKvGrid([
      ["生态类型 (adapter_t)", kv.ADAPTER_T || "—"],
      ["适配器 ID", adpId],
      ["VOOC / CPA SID", sid],
      ["协商功率 / 匹配", pwTxt + " · " + matchTxt]
    ]));

    var emarkMax = (P.num(kv.EMARK_CURR_MAX_MA, 0) > 0 || P.num(kv.EMARK_VOL_MAX_MV, 0) > 0)
      ? ((P.num(kv.EMARK_CURR_MAX_MA, 0) / 1000).toFixed(2).replace(/\.?0+$/, "") + "A / " + (P.num(kv.EMARK_VOL_MAX_MV, 0) / 1000).toFixed(1).replace(/\.0$/, "") + "V")
      : "—";
    var ccTxt = kv.CC_ORIENTATION === "1" ? "CC1" : (kv.CC_ORIENTATION === "2" ? "CC2" : (kv.CC_ORIENTATION === "0" || !kv.CC_ORIENTATION ? "—" : kv.CC_ORIENTATION));
    var formatVoterLines = function (prefix, rawList) {
      var out = [];
      for (var vi = 0; vi < rawList.length; vi++) {
        var m = /^([^=]+)=en=([01])\s+v=(-?\d+)$/.exec(rawList[vi]);
        if (m) {
          if (m[2] !== "1") continue;
          out.push(prefix + " " + m[1] + ": " + m[3] + " mA");
        } else {
          out.push(prefix + " " + rawList[vi]);
        }
      }
      return out;
    };
    var voterLines = [];
    if (isOnline && isUfcs) {
      voterLines = formatVoterLines("UFCS", P.splitPipe(kv.UFCS_VOTERS));
    } else if (isOnline && isPps) {
      voterLines = formatVoterLines("PPS", P.splitPipe(kv.PPS_VOTERS));
    }
    frag.appendChild(makeAdvSecTitle("线材与 EMark"));
    frag.appendChild(makeAdvKvGrid([
      ["EMark 线材类型", kv.EMARK_CABLE_TYPE || "无/未输出"],
      ["硬件版本 / 功率", (kv.EMARK_HW_VER || "—") + " / " + P.fmtMwToW(kv.EMARK_POWER_MW)],
      ["EMark 规格", emarkMax],
      ["CC 方向 / Type-C 合规", ccTxt + " / " + (kv.TYPEC_COMPLIANT || "—")],
      ["EMark 原始码", kv.EMARK_RAW || "—", true]
    ]));
    if (voterLines.length) {
      frag.appendChild(makeAdvSecTitle("内核线材与适配器投票上限"));
      frag.appendChild(makeAdvListBox(voterLines));
    }

    var formatPpsPdoItem = function (raw) {
      var m = /^([0-3])\s+(\S+)\s+(\S+)$/.exec(String(raw || "").trim());
      if (!m) return "PPS 档位 (" + raw + ")";
      var kind = m[1] === "0" ? "Fixed" : (m[1] === "3" ? "APDO (PPS)" : (m[1] === "1" ? "Battery" : "Variable"));
      return "PPS " + kind + ": " + m[2] + " / " + m[3];
    };
    var pdoLines = [];
    if (isVooc) {
      var voocLabel = (kv.CHARGE_TYPE === "13" || (ctZero && kv.ADAPTER_T === "vooc")) ? "VOOC" : "SVOOC";
      pdoLines.push(voocLabel + " 私有协议无 PDO/APDO 档位（仅通过 SID 与协商功率握手）");
    }
    var uPdos = P.splitPipe(kv.UFCS_PDOS);
    for (var ui = 0; ui < uPdos.length; ui++) pdoLines.push("UFCS " + uPdos[ui]);
    if (kv.PPS_PDO_ACTIVE) pdoLines.push("PPS 当前 " + kv.PPS_PDO_ACTIVE);
    var pPdos = P.splitPipe(kv.PPS_PDOS);
    for (var pi = 0; pi < pPdos.length; pi++) pdoLines.push(formatPpsPdoItem(pPdos[pi]));
    var pdCaps = P.splitPipe(kv.PD_SOURCE_CAPS);
    for (var di = 0; di < pdCaps.length; di++) {
      pdoLines.push((isVooc ? "PD 基础兜底 " : "PD ") + pdCaps[di]);
    }
    frag.appendChild(makeAdvSecTitle("PDO / APDO 档位"));
    frag.appendChild(makeAdvListBox(pdoLines));

    var mosTxt = kv.MOS_R_MOHM
      ? (kv.MOS_R_MOHM + " mΩ (n=" + (kv.MOS_R_SAMPLES || 0) + ", iin≈" + (kv.MOS_R_LAST_IIN || 0) + "mA)")
      : "—";
    var inpTxt = kv.INPUT_R_MOHM
      ? (kv.INPUT_R_MOHM + " mΩ (n=" + (kv.INPUT_R_SAMPLES || 0) + ", iin≈" + (kv.INPUT_R_LAST_IIN || 0) + "mA)")
      : "—";
    var battR = kv.BATT_RESISTANCE_RAW ? (kv.BATT_RESISTANCE_RAW + " (sysfs 原始值)") : "—";
    frag.appendChild(makeAdvSecTitle("阻抗口径（严格区分路径阻抗与电芯内阻）"));
    frag.appendChild(makeAdvKvGrid([
      ["UFCS MOS 节点阻抗", mosTxt],
      ["输入路径阻抗", inpTxt],
      ["电芯内阻 (battery/resistance)", battR, true]
    ]));
    var note = document.createElement("div");
    note.className = "adv-note";
    note.textContent = "说明：路径阻抗包含数据线、接口和主板电路损耗（已自动剔除低电流起步阶段），不等于纯数据线电阻。";
    frag.appendChild(note);

    body.replaceChildren(frag);
  }

  async function loadAdvInfo(forceRefresh, showToast, reqStatus) {
    if (advLoading) {
      if (!forceRefresh) advPendingReload = true;
      return;
    }
    var reqKey = P.advStatusKey(reqStatus || state.status);
    advLoading = true;
    try {
      var res = await B.execAsync(B.sh(forceRefresh ? "adv_info refresh" : "adv_info"));
      var kv = P.parseKV(res.out);
      var curKey = P.advStatusKey(state.status);
      if (!forceRefresh && reqKey && curKey && curKey !== reqKey) {
        advPendingReload = true;
        return;
      }
      if (P.isCmdOk(res, kv)) {
        advInfoData = kv;
        advLoadedStatusSig = curKey;
        advLastProtoKey = curKey;
        advLastSessionKey = P.advSessionKey(state.status);
        updateAdvCardSummary(kv);
        if (U.isMaskOpen("advBackdrop")) renderAdvSheet(kv);
        if (showToast) {
          if (kv.ADV_REFRESH_MISS === "1") {
            U.toast(kv.CAPTURED === "1" ? "当前 dmesg 已无握手记录，保留上次缓存" : "当前 dmesg 暂无握手记录");
          } else {
            U.toast(kv.CAPTURED === "1" ? "高级参数已刷新" : "已刷新实时节点（暂无握手缓存）");
          }
        }
      } else {
        advLastProtoKey = "";
        if (showToast) U.toast(P.formatCmdError(res, kv, "读取高级参数失败", state.status));
      }
    } finally {
      advLoading = false;
      if (advPendingReload) {
        advPendingReload = false;
        if (state.tab === "overview" || U.isMaskOpen("advBackdrop")) {
          maybeSyncAdvInfo(false);
        }
      }
    }
  }

  function openAdvSheet() {
    if ($("openAdvInfoBtn")) $("openAdvInfoBtn").setAttribute("aria-expanded", "true");
    U.openSheetMask("advBackdrop", "advSheet");
    var curSig = P.advStatusKey(state.status);
    if (advInfoData && (!curSig || advLoadedStatusSig === curSig)) {
      renderAdvSheet(advInfoData);
    } else if ($("advSheetBody")) {
      U.setText("advSheetSub", "正在读取当前会话参数…");
      $("advSheetBody").replaceChildren();
    }
    loadAdvInfo(false, false, state.status);
  }

  function closeAdvSheet() {
    U.closeSheetMask("advBackdrop", "advSheet");
    if ($("openAdvInfoBtn")) $("openAdvInfoBtn").setAttribute("aria-expanded", "false");
  }

  function openReconSheet() {
    var pre = $("reconPre");
    if (state.reconLoaded && state.reconText && pre && pre.textContent !== state.reconText) {
      pre.textContent = state.reconText;
    }
    U.openSheetMask("reconBackdrop", "reconSheet");
    if (state.reconLoaded && state.reconText) return;
    if (reconTimer) clearTimeout(reconTimer);
    reconTimer = setTimeout(function () {
      reconTimer = null;
      if (U.isMaskOpen("reconBackdrop")) loadRecon(false, false);
    }, 390);
  }

  function closeReconSheet() {
    if (reconTimer) { clearTimeout(reconTimer); reconTimer = null; }
    U.closeSheetMask("reconBackdrop", "reconSheet");
  }

  function openLogSheet() {
    U.openSheetMask("logBackdrop", "logSheet");
    if (!state.rawLogs) loadLogs();
  }

  function closeLogSheet() {
    U.closeSheetMask("logBackdrop", "logSheet");
  }

  function bindAdvAndDiagSheetEvents() {
    U.onEl("openAdvInfoBtn", "click", openAdvSheet);
    U.onEl("advCloseBtn", "click", closeAdvSheet);
    U.onEl("advBackdrop", "click", function (e) {
      if (e.target === $("advBackdrop")) closeAdvSheet();
    });
    U.onEl("reloadAdvBtn", "click", function () {
      if (advLoading) return;
      loadAdvInfo(true, true);
    });

    U.onEl("openReconBtn", "click", openReconSheet);
    U.onEl("reconCloseBtn", "click", closeReconSheet);
    U.onEl("reconBackdrop", "click", function (e) {
      if (e.target === $("reconBackdrop")) closeReconSheet();
    });
    U.onEl("reloadReconBtn", "click", async function () {
      if (state.busy || reconLoading) return;
      U.setBusy(true);
      try {
        if (await loadRecon(true, false)) U.toast("硬件侦察已更新");
      } finally { U.setBusy(false); }
    });
    U.onEl("copyReconBtn", "click", async function () {
      if (!state.reconText) { U.toast("暂无可复制的报告"); return; }
      try {
        if (navigator.clipboard && navigator.clipboard.writeText) {
          await navigator.clipboard.writeText(state.reconText);
          U.toast("已复制脱敏侦察报告");
          return;
        }
      } catch (e) {}
      try {
        var ta = document.createElement("textarea");
        ta.value = state.reconText;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        document.execCommand("copy");
        document.body.removeChild(ta);
        U.toast("已复制脱敏侦察报告");
      } catch (e2) {
        U.toast("复制失败，请长按文本选取");
      }
    });

    U.onEl("openLogBtn", "click", openLogSheet);
    U.onEl("logCloseBtn", "click", closeLogSheet);
    U.onEl("logBackdrop", "click", function (e) {
      if (e.target === $("logBackdrop")) closeLogSheet();
    });

    U.onEl("reloadLogBtn", "click", async function () {
      if (await loadLogs()) U.toast("日志已刷新");
    });

    U.onEl("exportLogBtn", "click", async function () {
      if (state.busy) return;
      U.setBusy(true);
      try {
        var res2 = await B.execAsync(B.sh("export log"));
        var kv2 = P.parseKV(res2.out);
        U.toast(P.isCmdOk(res2, kv2) ? ("已导出: " + kv2.PATH) : P.formatCmdError(res2, kv2, "导出失败", state.status));
      } finally { U.setBusy(false); }
    });

    var logFilters = $("logFilters");
    var fBtns = logFilters ? logFilters.querySelectorAll(".chip-btn") : [];
    for (var fi = 0; fi < fBtns.length; fi++) {
      fBtns[fi].addEventListener("click", function () {
        for (var x = 0; x < fBtns.length; x++) fBtns[x].classList.remove("active");
        this.classList.add("active");
        state.logFilter = this.getAttribute("data-filter");
        renderLogs();
      });
    }
  }

  root.CVCHG.adv = {
    loadLogs: loadLogs,
    renderLogs: renderLogs,
    loadRecon: loadRecon,
    isReconLoading: isReconLoading,
    maybeSyncAdvInfo: maybeSyncAdvInfo,
    syncAdvFromStatus: syncAdvFromStatus,
    loadAdvInfo: loadAdvInfo,
    openAdvSheet: openAdvSheet,
    closeAdvSheet: closeAdvSheet,
    openReconSheet: openReconSheet,
    closeReconSheet: closeReconSheet,
    openLogSheet: openLogSheet,
    closeLogSheet: closeLogSheet,
    bindAdvAndDiagSheetEvents: bindAdvAndDiagSheetEvents
  };
})(window);
