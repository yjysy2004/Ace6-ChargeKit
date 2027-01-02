/* cvchg WebUI 纯解析、格式化与校验逻辑（零 DOM / Bridge 依赖，可独立 node --test 验证） */
(function (root, factory) {
  var C = (typeof module !== "undefined" && module.exports)
    ? require("./constants.js")
    : (root.CVCHG && root.CVCHG.constants);
  var api = factory(C);
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  } else {
    root.CVCHG = root.CVCHG || {};
    root.CVCHG.parsers = api;
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function (C) {
  "use strict";

  function num(v, fallback) {
    if (v === "" || v === null || v === undefined) return fallback !== undefined ? fallback : 0;
    var n = Number(v);
    return isFinite(n) ? n : (fallback !== undefined ? fallback : 0);
  }

  function valOr(v, fallback) {
    return (v !== undefined && v !== null && v !== "") ? v : fallback;
  }

  function pad2(n) {
    return (n < 10 ? "0" : "") + n;
  }

  function isSafeDir(dir) {
    return typeof dir === "string" && dir.length > 0 && dir.length <= 200 &&
      dir.charAt(0) === "/" && dir.indexOf("..") < 0 && /^\/[A-Za-z0-9_.\/-]+$/.test(dir);
  }

  function isValidCsvName(name) {
    return typeof name === "string" && C.CSV_NAME_RE.test(name);
  }

  function parseKV(text) {
    var out = {};
    var bodySplit = String(text || "").split(/\r?\n---BEGIN---(?:\r?\n|$)/);
    var head = bodySplit[0];
    var lines = head.split(/\r?\n/);
    for (var i = 0; i < lines.length; i++) {
      var line = lines[i];
      var eq = line.indexOf("=");
      if (eq <= 0) continue;
      var k = line.slice(0, eq).trim();
      if (!/^[A-Z][A-Z0-9_]*$/.test(k)) continue;
      out[k] = line.slice(eq + 1).trim();
    }
    if (bodySplit.length > 1) out._BODY = bodySplit.slice(1).join("\n---BEGIN---\n");
    return out;
  }

  function isCmdOk(res, kv) {
    return !!(res && res.code === 0 && kv && kv.RESULT === "ok");
  }

  function splitPipe(s) {
    return String(s || "").split("|").map(function (x) { return x.trim(); }).filter(Boolean);
  }

  function canUseSvoocAccel(d) {
    if (!d) return false;
    return d.CAPS_AP_VOOCPHY === "1"
      ? d.HOOK_LOADED === "1"
      : d.CAPS_ADSP_VOOC_ASSIST === "1";
  }

  function liveProtoName(d) {
    var ct = String((d && d.CHARGE_TYPE) || "0");
    if (ct === "14") {
      if (d && d.CFG_SVOOC_CV_ENABLE !== "0" && d.CFG_VOOC_ENABLE !== "0") {
        if (d.CAPS_AP_VOOCPHY === "1") return "SVOOC (AP 加速)";
        if (d.CAPS_ADSP_VOOC_ASSIST === "1") return "SVOOC (ADSP 温控)";
      }
      return "SVOOC (原厂旁路)";
    }
    return C.PROTO_MAP[ct] || ("type=" + ct);
  }

  function getPolicy(d) {
    var s = d || {};
    var fvDefault = num(s.POLICY_FV_DEFAULT, 4560);
    var ppsClamp = num(s.POLICY_PPS_CLAMP_MV, 4480);
    var ppsValMax = num(s.POLICY_PPS_VALIDATE_MAX_MV, Math.min(ppsClamp + 10, 4550));
    var capMax = num(s.POLICY_UFCS_CAP_MAX, 9100);
    var ufcsMaxW = num(s.POLICY_UFCS_MAX_W, Math.round(capMax * 11 / 1000));
    var svoocMaxW = num(s.POLICY_SVOOC_MAX_W, 0);
    var ufcsLtSvooc = s.POLICY_UFCS_LT_SVOOC === "1" || (svoocMaxW > 0 && ufcsMaxW + 10 <= svoocMaxW);
    var warmTarget = num(s.POLICY_WARM_TARGET, 495);
    var overHigh = num(s.POLICY_OVER_HIGH, 510);
    var engageMaxTemp = num(s.POLICY_ENGAGE_MAX_TEMP, 495);
    return {
      fvDefault: fvDefault,
      ppsClamp: ppsClamp,
      ppsValMax: ppsValMax,
      capMax: capMax,
      ufcsMaxW: ufcsMaxW,
      svoocMaxW: svoocMaxW,
      ufcsLtSvooc: ufcsLtSvooc,
      warmTarget: warmTarget,
      overHigh: overHigh,
      engageMaxTemp: engageMaxTemp
    };
  }

  function getUvInfo(d) {
    var s = d || {};
    var conflict = String(s.UV_CONFLICT || "none").trim();
    if (!conflict) conflict = "none";
    var supported = s.UV_SUPPORTED === "1" && conflict === "none";
    var reason = String(s.UV_UNSUPPORTED_REASON || (supported ? "none" : "no_ddrc_table")).trim();
    var uvThr = num(s.UV_UV_THR_MV, 0);
    var freshV0 = num(s.UV_FRESH_V0_MV, 0);
    var freshV1 = num(s.UV_FRESH_V1_MV, 0);
    var minMv = num(s.UV_MIN_MV, 0);
    var maxMv = num(s.UV_MAX_MV, 0);
    var defaultTarget = num(s.UV_DEFAULT_TARGET_MV, 0);
    var active = supported && s.UV_ACTIVE === "1";
    var targetEff = num(s.UV_TARGET_EFF_MV, 0);
    var effShutdown = num(s.UV_EFF_SHUTDOWN_MV, 0);
    var origVbat0 = num(s.UV_ORIG_VBAT0_MV, 0);
    var vbatUv = num(s.UV_VBAT_UV_MV, 0);
    var policyApplied = s.UV_POLICY_APPLIED === "1";
    var policyWarn = String(s.UV_POLICY_WARN || "").trim();
    var cfgEnable = s.CFG_UV_UNLOCK_ENABLE === "1";
    var cfgTarget = Math.round(num(s.CFG_UV_TARGET_MV, 0));
    var cfgNoSuperPs = s.CFG_UV_NO_SUPER_PS !== "0";
    var displayTarget = cfgTarget > 0 ? cfgTarget : defaultTarget;
    return {
      supported: supported,
      reason: reason,
      conflict: conflict,
      uvThr: uvThr,
      freshV0: freshV0,
      freshV1: freshV1,
      minMv: minMv,
      maxMv: maxMv,
      defaultTarget: defaultTarget,
      active: active,
      targetEff: targetEff,
      effShutdown: effShutdown,
      origVbat0: origVbat0,
      vbatUv: vbatUv,
      policyApplied: policyApplied,
      policyWarn: policyWarn,
      cfgEnable: cfgEnable,
      cfgTarget: cfgTarget,
      cfgNoSuperPs: cfgNoSuperPs,
      displayTarget: displayTarget
    };
  }

  function describeUvStatus(d) {
    var uv = getUvInfo(d);
    if (uv.conflict !== "none") {
      return {
        cls: "amber",
        pill: "与 " + uv.conflict + " 冲突停用",
        desc: "检测到独立解容模块 " + uv.conflict + " 已启用，当前功能已自动停用避免冲突",
        diagMain: "已停用 (" + uv.conflict + ")",
        diagSub: "检测到独立解容模块运行中"
      };
    }
    if (!uv.supported) {
      var noVot = uv.reason === "no_votable";
      return {
        cls: "gray",
        pill: noVot ? "缺少控制节点" : "非硅碳不支持",
        desc: noVot
          ? "当前系统缺少关机电压控制节点，不支持此功能"
          : "当前机型未检测到硅碳电池欠压表，出于安全已禁止启用",
        diagMain: noVot ? "节点缺失" : "非硅碳不支持",
        diagSub: noVot ? "缺少关机电压控制节点" : "无硅碳电池欠压表"
      };
    }
    var origText = uv.origVbat0 > 0 ? ("原厂 " + uv.origVbat0 + "mV") : ("出厂基准 " + uv.freshV0 + "mV");
    if (uv.active) {
      var curMv = uv.effShutdown || uv.targetEff || uv.defaultTarget;
      return {
        cls: "green",
        pill: "已生效 " + curMv + "mV",
        desc: "已下调软件欠压关机门槛 · " + origText,
        diagMain: "已生效 " + curMv + "mV",
        diagSub: origText + " · 1%省电" + (uv.policyApplied ? "已禁用" : (uv.cfgNoSuperPs ? "待同步" : "原厂"))
      };
    }
    if (uv.cfgEnable) {
      return {
        cls: "blue",
        pill: "待服务同步",
        desc: "已设为 " + (uv.targetEff || uv.defaultTarget) + "mV，将在服务同步后生效 · " + origText,
        diagMain: "待服务同步",
        diagSub: "目标 " + (uv.targetEff || uv.defaultTarget) + "mV · " + origText
      };
    }
    return {
      cls: "gray",
      pill: "原厂默认" + (uv.origVbat0 > 0 ? (" (" + uv.origVbat0 + "mV)") : ""),
      desc: "下调软件欠压关机门槛 · 范围 " + uv.minMv + "–" + uv.maxMv + "mV",
      diagMain: "未启用 (原厂)",
      diagSub: origText + " · 范围 " + uv.minMv + "–" + uv.maxMv + "mV"
    };
  }

  function formatCmdError(res, kv, fallbackMsg, statusObj) {
    var code = (kv && (kv.CODE || kv.ERR)) || (res && res.err) || "";
    var pol = getPolicy(statusObj);
    var uv = getUvInfo(statusObj);
    var base;
    if (code === "pps_sp_needs_ladder") {
      base = "关闭阶梯钩子前，请先将 PPS_SETPOINT 降至 ≤" + pol.ppsValMax + "mV";
    } else if (code === "uv_target_out_of_range" && uv.minMv > 0 && uv.maxMv > 0) {
      base = "目标关机电压需在本机安全范围 " + uv.minMv + "–" + uv.maxMv + "mV 内";
    } else if (code === "invalid_temp_bounds") {
      base = "高温退回阈值无效：需满足 30°C ≤ 恢复 < 退回 ≤ " + (pol.engageMaxTemp / 10).toFixed(1) + "°C";
    } else if (code === "invalid_value" && kv && kv.DETAIL === "THERMAL_TARGET") {
      base = "目标平衡温度需在 30.0 – " + (pol.engageMaxTemp / 10).toFixed(1) + "°C 范围内";
    } else if (code === "invalid_value" && kv && kv.DETAIL === "NIGHT_THERMAL_TARGET") {
      base = "夜间目标温度需在 30.0 – " + (pol.engageMaxTemp / 10).toFixed(1) + "°C 范围内";
    } else if (code === "invalid_value" && kv && kv.DETAIL === "FULL_HOOK_MAX_TEMP") {
      base = "满充拦截温度需在 30.0 – " + (pol.engageMaxTemp / 10).toFixed(1) + "°C 范围内";
    } else if (code === "invalid_value" && kv && kv.DETAIL === "NIGHT_THERMAL_WINDOW") {
      base = "夜间温控开始与结束时间不能相同";
    } else if (code === "invalid_value" && kv && (kv.DETAIL === "NIGHT_THERMAL_START" || kv.DETAIL === "NIGHT_THERMAL_END")) {
      base = "夜间温控时间格式无效（需为 00:00–23:59）";
    } else {
      base = C.ERR_MAP[code] || (fallbackMsg + (code ? (": " + code) : (res && res.code !== 0 ? (" (exit=" + res.code + ")") : "")));
    }
    if (kv && kv.DETAIL) return base + " (" + kv.DETAIL + ")";
    return base;
  }

  // full_stat = "seen blocked kprobe_ok"
  function parseFullStat(d) {
    var p = String((d && d.FULL_STAT) || "").trim().split(/\s+/);
    return {
      seen: p.length >= 1 ? num(p[0], 0) : 0,
      blocked: p.length >= 2 ? num(p[1], 0) : 0,
      kprobeOk: p.length >= 3 ? p[2] !== "0" : true
    };
  }

  // warm_stat = "u_ok u_cap u_act u_orig p_ok p_cap p_act p_orig calls patched skipped u_tgt u_hi p_tgt p_hi"
  function parseWarmStat(d) {
    var p = String((d && d.WARM_STAT) || "").trim().split(/\s+/);
    if (p.length < 11) {
      return { valid: false, uOk: false, uCap: false, uAct: false, uOrig: 0, pOk: false, pCap: false, pAct: false, pOrig: 0, calls: 0, patched: 0, skipped: 0 };
    }
    return {
      valid: true,
      uOk: p[0] === "1", uCap: p[1] === "1", uAct: p[2] === "1", uOrig: num(p[3], 0),
      pOk: p[4] === "1", pCap: p[5] === "1", pAct: p[6] === "1", pOrig: num(p[7], 0),
      calls: num(p[8], 0), patched: num(p[9], 0), skipped: num(p[10], 0)
    };
  }

  // pdo_stat = "ok err_off ready_rn ready_imm online_off has_exit hits recovered skipped"
  function parsePdoStat(d) {
    var p = String((d && d.PDO_STAT) || "").trim().split(/\s+/);
    if (p.length < 9) {
      return { valid: false, ok: false, hits: 0, recovered: 0, skipped: 0 };
    }
    return {
      valid: true,
      ok: p[0] === "1",
      hits: num(p[6], 0),
      recovered: num(p[7], 0),
      skipped: num(p[8], 0)
    };
  }

  // svooc_stat = ABI=7 18-col: "curr_ok full_ok warm_ok ap_seen req_lvl cp_fault curr_patched full_blocked warm_cap warm_act warm_orig warm_tgt warm_hi pcc_bypass vphy_warm_act txbuff_ok init_orig init_sent"
  // Backward-tolerant of legacy 19/16/13-col layouts (legacy col 13 was unused ap_fast).
  function parseSvoocStat(d) {
    var p = String((d && d.SVOOC_STAT) || "").trim().split(/\s+/);
    if (p.length < 13) {
      return { valid: false, currOk: false, fullOk: false, warmOk: false, apSeen: 0, reqLvl: 0, cpFault: 0, currPatched: 0, fullBlocked: 0, warmCap: false, warmAct: false, warmOrig: 0, warmTgt: 0, warmHi: 0, pccBypass: false, vphyWarmAct: false, txbuffOk: false, initOrig: 0, initSent: false };
    }
    var base = {
      valid: true,
      currOk: p[0] === "1", fullOk: p[1] === "1", warmOk: p[2] === "1",
      apSeen: num(p[3], 0), reqLvl: num(p[4], 0), cpFault: num(p[5], 0),
      currPatched: num(p[6], 0), fullBlocked: num(p[7], 0),
      warmCap: p[8] === "1", warmAct: p[9] === "1",
      warmOrig: num(p[10], 0), warmTgt: num(p[11], 0), warmHi: num(p[12], 0),
      pccBypass: false, vphyWarmAct: false, txbuffOk: false, initOrig: 0, initSent: false
    };
    if (p.length >= 19) {
      base.pccBypass = p[14] === "1";
      base.vphyWarmAct = p[15] === "1";
      base.txbuffOk = p[16] === "1";
      base.initOrig = num(p[17], 0);
      base.initSent = p[18] === "1";
    } else if (p.length >= 18) {
      base.pccBypass = p[13] === "1";
      base.vphyWarmAct = p[14] === "1";
      base.txbuffOk = p[15] === "1";
      base.initOrig = num(p[16], 0);
      base.initSent = p[17] === "1";
    } else if (p.length >= 16) {
      base.pccBypass = p[14] === "1";
      base.vphyWarmAct = p[15] === "1";
    }
    return base;
  }

  // tfg_stat = "ok temp01 seq" (read-only protection-board fuel-gauge die temp; OEM TFG_VOTER cuts at 80.0C)
  function parseTfgStat(d) {
    var p = String((d && d.TFG_STAT) || "").trim().split(/\s+/);
    if (p.length < 3) return { valid: false, ok: false, temp01: 0, seq: 0 };
    return { valid: true, ok: p[0] === "1", temp01: num(p[1], 0), seq: num(p[2], 0) };
  }

  // pps_unlock_stat = "scan_ok captured active orig_ma cur_ma target_ma canary patched"
  function parsePpsUnlockStat(d) {
    var p = String((d && d.PPS_UNLOCK_STAT) || "").trim().split(/\s+/);
    if (p.length < 8) {
      return { valid: false, scanOk: false, captured: false, active: false, origMa: 0, curMa: 0, targetMa: 0, canary: false, patched: 0 };
    }
    return {
      valid: true,
      scanOk: p[0] === "1",
      captured: p[1] === "1",
      active: p[2] === "1",
      origMa: num(p[3], 0),
      curMa: num(p[4], 0),
      targetMa: num(p[5], 0),
      canary: p[6] === "1",
      patched: num(p[7], 0)
    };
  }

  function describeShellInject(d, ctx) {
    var shInjOn = d.CFG_SHELL_TEMP_INJECT !== "0";
    var shNodeOk = d.CAPS_SHELL_INJECT !== "0" && d.SHELL_INJECT_NODE_OK !== "0";
    var injC = (num(d.CFG_SHELL_TEMP_INJECT_VAL, 360) / 10).toFixed(1);
    var gate01 = num(d.SHELL_INJECT_GATE_TEMP, d.CHARGE_TYPE === "14" ? 330 : 370);
    var gateC = (gate01 / 10).toFixed(1);
    var st = String(d.SHELL_INJECT_STATE || "").trim();
    if (!st) {
      if (!shNodeOk) st = "unavailable";
      else if (!shInjOn) st = "off";
      else if (d.SHELL_INJECT_ACTIVE === "1") st = "active";
      else if (ctx && ctx.isHt) st = "ht_restored";
      else if (ctx && ctx.isBypass) st = "bypass_restored";
      else if (d.WIRED_ONLINE !== "1") st = "unplugged";
      else st = "standby";
    }
    if (st === "unavailable") return { cls: "gray", text: "节点不可用", short: "节点不可用" };
    if (st === "off") return { cls: "gray", text: "未启用", short: "已关闭" };
    if (st === "active") return { cls: "green", text: "注入中 " + injC + "°C", short: "注入中 " + injC + "°C" };
    if (st === "ht_restored") return { cls: "amber", text: "高温已还原", short: "高温已还原" };
    if (st === "bypass_restored") return { cls: "amber", text: "旁路已还原", short: "旁路已还原" };
    if (st === "unplugged") return { cls: "gray", text: "未插电待命", short: "未插电待命" };
    if (st === "idle_proto") return { cls: "gray", text: "非快充原厂壳温", short: "非快充保持原厂" };
    return { cls: "blue", text: "低温待命 (≥" + gateC + "°C)", short: "低温待命 (≥" + gateC + "°C 介入)" };
  }

  function describeTimerReset(d) {
    var s = d || {};
    var ufcsTrCap = s.CAPS_UFCS !== "0";
    var apVphyCap = s.CAPS_AP_VOOCPHY === "1";
    var adspAssistCap = s.CAPS_ADSP_VOOC_ASSIST === "1";
    var voocDisCap = s.CAPS_VOOC_DISABLE !== "0";
    var apSvoocTrCap = apVphyCap && voocDisCap;
    if (apVphyCap) {
      if (ufcsTrCap && apSvoocTrCap) {
        return "充电器限流降档时自动模拟重插以恢复功率，本机 UFCS / AP-SVOOC 均支持";
      }
      if (ufcsTrCap) {
        return "充电器限流降档时自动模拟重插以恢复功率，本机仅支持 UFCS";
      }
      if (apSvoocTrCap) {
        return "充电器限流降档时自动模拟重插以恢复功率，本机仅支持 AP-SVOOC";
      }
      return "本机缺少所需控制节点，暂不支持";
    }
    if (adspAssistCap) {
      return ufcsTrCap
        ? "充电器限流降档时自动模拟重插以恢复功率，本机仅支持 UFCS"
        : "本机暂不支持伪插拔";
    }
    return ufcsTrCap
      ? "充电器限流降档时自动模拟重插以恢复功率，仅支持 UFCS 与 AP-SVOOC"
      : "本机无 UFCS 节点，暂不生效";
  }

  // puc_stat = "calls patched kprobe_ok poisoned src desc_off skipped reason"
  function ladderStateText(d, compact) {
    if (!d || d.HOOK_LOADED !== "1") return compact ? "未加载" : "模块未加载";
    var p = ((d.PUC_STAT) || "").split(/\s+/);
    if (p.length >= 8) {
      if (p[3] === "1") return compact ? "已停止改写 (需重置)" : "已停止改写（校验失败，需重置）";
      if (p[2] === "0") return compact ? "未注册" : "未注册（锚点解析失败）";
    }
    if (d.LADDER_HOOK === "2") return compact ? "全表生效中" : "内核全表生效中 (UFCS PR)";
    if (d.LADDER_HOOK === "1") return compact ? "生效中" : "内核生效中";
    if (d.CFG_LADDER_HOOK_ENABLE !== "0") return compact ? "等待接管启用" : "已配置（等待接管启用）";
    return "未启用";
  }

  function formatHhmm(v, fallback) {
    var n = Math.round(num(v, fallback));
    if (!isFinite(n) || n < 0 || n > 2359 || (n % 100) >= 60) n = fallback;
    var hh = Math.floor(n / 100);
    var mm = n % 100;
    return pad2(hh) + ":" + pad2(mm);
  }

  function parseHhmmPair(str, fbH, fbM) {
    var m = /^(\d{1,2}):(\d{2})$/.exec(String(str || "").trim());
    if (!m) return [fbH, fbM];
    var h = Number(m[1]), mn = Number(m[2]);
    if (!isFinite(h) || h < 0 || h > 23 || !isFinite(mn) || mn < 0 || mn > 59) return [fbH, fbM];
    return [h, mn];
  }

  function formatFieldValue(intVal, scale) {
    return scale === 10 ? (intVal / 10).toFixed(1) : String(intVal);
  }

  function tuningCfgSig(d) {
    var parts = [];
    for (var i = 0; i < C.FORM_FIELDS.length; i++) {
      parts.push(valOr(d["CFG_" + C.FORM_FIELDS[i][0]], ""));
    }
    for (var s = 0; s < C.SWITCH_FIELDS.length; s++) {
      parts.push(valOr(d["CFG_" + C.SWITCH_FIELDS[s][0]], ""));
    }
    parts.push(valOr(d.CFG_NIGHT_THERMAL_START, "2300"));
    parts.push(valOr(d.CFG_NIGHT_THERMAL_END, "700"));
    parts.push(valOr(d.CFG_CELL_SERIES, "0"));
    parts.push(valOr(d.CFG_UV_TARGET_MV, "0"));
    parts.push(valOr(d.UV_SUPPORTED, "0"));
    parts.push(valOr(d.UV_MIN_MV, "0"));
    parts.push(valOr(d.UV_MAX_MV, "0"));
    return parts.join("|");
  }

  // 完整跨键预校验（与 src/rust/config.rs Config::validate_for 一致），返回错误文案或 null
  function validateConfBeforeSave(vals, pol, opts) {
    var touchedNightWin = !!(opts && opts.touchedNightWin);
    var touchedUv = !!(opts && opts.touchedUv);
    var uvInfo = opts && opts.uvInfo;
    if (vals.NIGHT_THERMAL_START === vals.NIGHT_THERMAL_END && (vals.NIGHT_THERMAL_ENABLE === 1 || touchedNightWin)) {
      return "夜间温控开始时间与结束时间不能相同";
    }
    if (touchedUv && uvInfo) {
      if (vals.UV_UNLOCK_ENABLE === 1) {
        if (uvInfo.conflict && uvInfo.conflict !== "none") {
          return "检测到独立解容模块 (" + uvInfo.conflict + ") 已启用，当前功能已自动停用";
        }
        if (!uvInfo.supported) {
          return C.ERR_MAP.uv_unsupported_device;
        }
      }
      if (uvInfo.supported && vals.UV_TARGET_MV > 0 && (vals.UV_TARGET_MV < uvInfo.minMv || vals.UV_TARGET_MV > uvInfo.maxMv)) {
        return "目标关机电压需在本机安全范围 " + uvInfo.minMv + "–" + uvInfo.maxMv + "mV 内";
      }
    }
    if (vals.UFCS_ENABLE === 0 && vals.VOOC_ENABLE === 0 && vals.PPS_ENABLE === 0) {
      return "至少保留一种快充协议，不能同时关闭 UFCS / VOOC / PPS";
    }
    if (vals.ENGAGE_RESUME_TEMP >= vals.ENGAGE_MAX_TEMP) {
      return "恢复阈值 RESUME_TEMP 必须小于退回阈值 MAX_TEMP";
    }
    if (vals.ENGAGE_MAX_TEMP > pol.engageMaxTemp) {
      return "退回阈值 MAX_TEMP 不能大于当前机型上限 " + (pol.engageMaxTemp / 10).toFixed(1) + "°C";
    }
    if (vals.THERMAL_TARGET !== undefined && vals.THERMAL_TARGET > pol.engageMaxTemp) {
      return "目标平衡温度不能大于当前机型上限 " + (pol.engageMaxTemp / 10).toFixed(1) + "°C";
    }
    if (vals.NIGHT_THERMAL_TARGET !== undefined && vals.NIGHT_THERMAL_TARGET > pol.engageMaxTemp) {
      return "夜间目标温度不能大于当前机型上限 " + (pol.engageMaxTemp / 10).toFixed(1) + "°C";
    }
    if (vals.FULL_HOOK_MAX_TEMP !== undefined && vals.FULL_HOOK_MAX_TEMP > pol.engageMaxTemp) {
      return "满充拦截温度不能大于当前机型上限 " + (pol.engageMaxTemp / 10).toFixed(1) + "°C";
    }
    if (vals.WARN_ZONE >= vals.STOP_ZONE) {
      return "慢升区 WARN_ZONE (" + vals.WARN_ZONE + "mV) 必须小于停升区 STOP_ZONE (" + vals.STOP_ZONE + "mV)";
    }
    if (vals.STOP_ZONE >= vals.SETPOINT) {
      return "停升区 STOP_ZONE (" + vals.STOP_ZONE + "mV) 必须小于目标 SETPOINT (" + vals.SETPOINT + "mV)";
    }
    if (vals.SETPOINT >= vals.HARD_RED) {
      return "目标 SETPOINT (" + vals.SETPOINT + "mV) 必须小于硬红线 HARD_RED (" + vals.HARD_RED + "mV)";
    }
    if (vals.HARD_RED >= vals.FAILSAFE) {
      return "硬红线 HARD_RED (" + vals.HARD_RED + "mV) 必须小于锁存线 FAILSAFE (" + vals.FAILSAFE + "mV)";
    }
    if (vals.VOLT_MAX < vals.SETPOINT) {
      return "急降阈值 VOLT_MAX (" + vals.VOLT_MAX + "mV) 不能小于目标 SETPOINT (" + vals.SETPOINT + "mV)";
    }
    if (vals.FV_TARGET < vals.SETPOINT) {
      return "FV 节点上限 FV_TARGET (" + vals.FV_TARGET + "mV) 不能小于目标 SETPOINT (" + vals.SETPOINT + "mV)";
    }
    if (vals.FAILSAFE_RECOVER_MV > vals.WARN_ZONE) {
      return "解锁电压 FAILSAFE_RECOVER_MV (" + vals.FAILSAFE_RECOVER_MV + "mV) 不能大于慢升区 WARN_ZONE (" + vals.WARN_ZONE + "mV)";
    }
    if (vals.LADDER_HOOK_ENABLE === 0 && vals.PPS_SETPOINT > pol.ppsValMax) {
      return "阶梯钩子关闭时 PPS_SETPOINT (" + vals.PPS_SETPOINT + "mV) 不能大于 " + pol.ppsValMax + "mV";
    }
    return null;
  }

  function filterLogLines(rawLogs, filter) {
    var lines = String(rawLogs || "").split(/\r?\n/);
    var filtered = [];
    var totalLines = 0;
    for (var i = 0; i < lines.length; i++) {
      var l = lines[i];
      if (!l) continue;
      totalLines++;
      if (filter === "events") {
        if (/ENGAGE|RE-ENGAGE|CAP |HIGH_TEMP_RELEASE|HIGH_TEMP_HOLD|HIGH_TEMP_BOOT_HOLD|HIGH_TEMP_RESUME|LOW_TEMP_RELEASE|LOW_TEMP_HOLD|LOW_TEMP_RESUME|HIGH_R_MODE|KERNEL_SAFETY|TFG_PROTECT|CP_HEADROOM|HW_TRIP|PPS_MOS_WD|ADSP_VOOC_ASSIST|TIMER_RESET|TR_VERIFY|TR_LATCH|PPS_FLOOR_RELIEF|PPS_UNLOCK_55W|TERMINATE|DONE_FULL_RESUME|WARM_HOOK|FULL_HOOK|LADDER_HOOK|LADDER_MV|PDO_HOOK|SVOOC_FULL_HOOK|SVOOC_WARM_HOOK|PLC_BYPASS|PLC_RESUME|SHELL_INJECT|BYPASS_FORCE_BUCK|BUS_DROP|DROP_RESET|DROP_DECAY|FAILSAFE|HARD_RED|EMERG|PROTO_SWITCH|PROTO_LOST|UFCS_ENABLE|VOOC_ENABLE|PPS_ENABLE|ALL_PROTOCOLS_DISABLED|NIGHT_THERMAL|THERMAL_ANCHOR|THERMAL_RECOVER|ADV_CAPTURE|STOP_AND_CLEAR|CONTROLLER_PANIC|start /.test(l)) filtered.push(l);
      } else if (filter === "warn") {
        if (/FAILSAFE|HARD_RED|EMERG|CP_HEADROOM|HW_TRIP|PPS_MOS_WD|BUS_DROP|DROP_GATE|drop limit|HIGH_TEMP_RELEASE|HIGH_TEMP_HOLD|HIGH_TEMP_BOOT_HOLD|LOW_TEMP_RELEASE|LOW_TEMP_HOLD|HIGH_R_MODE|KERNEL_SAFETY|TFG_PROTECT|ADSP_VOOC_ASSIST_RELEASE|LADDER_HOOK_DEAD|PPS_UNLOCK_55W_CANARY|ALL_PROTOCOLS_DISABLED|STOP_AND_CLEAR|CONTROLLER_PANIC|PANIC|FAIL|ERROR|MISSING|REPLUG|RELEASE_ALL|CLEANUP|PROTO_LOST|TR_LATCH|TIMER_RESET_GRACE_EXPIRED/.test(l)) filtered.push(l);
      } else {
        filtered.push(l);
      }
    }
    return { filtered: filtered, totalLines: totalLines };
  }

  function advSessionKey(d) {
    if (!d) return "";
    return [
      String(d.WIRED_ONLINE || ""),
      String(d.CHARGE_TYPE || "")
    ].join("|");
  }

  function advStatusKey(d) {
    if (!d) return "";
    return [
      String(d.WIRED_ONLINE || ""),
      String(d.CHARGE_TYPE || ""),
      String(d.ADV_SIG || ""),
      String(d.ADAPTER_POWER || "")
    ].join("|");
  }

  function fmtMwToW(mw) {
    var n = num(mw, 0);
    return n > 0 ? ((n / 1000).toFixed(n % 1000 === 0 ? 0 : 1) + " W") : "—";
  }

  function resolveAdvPowerMw(kv) {
    var live = num(kv.LIVE_ADAPTER_POWER_MW, 0);
    var cap = num(kv.ADAPTER_POWER_MW, 0);
    if (kv.ONLINE === "1" && live > 0) return live;
    return cap || live;
  }

  function fmtAdvAdapterLabel(raw) {
    var s = String(raw || "").trim();
    if (!s) return "";
    var low = s.toLowerCase();
    var map = {
      pps: "PPS",
      pd: "PD",
      svooc: "SVOOC",
      vooc: "VOOC",
      ufcs: "UFCS",
      qc: "QC",
      sdp: "SDP",
      cdp: "CDP",
      dcp: "DCP"
    };
    if (map[low]) return map[low];
    var idx = low.indexOf("_");
    if (idx > 0) {
      var head = low.slice(0, idx);
      var tail = s.slice(idx + 1);
      if (map[head] && tail) return map[head] + " (" + tail + ")";
    }
    return s.toUpperCase();
  }

  function fmtDuration(sec) {
    var s = Math.max(0, Math.round(Number(sec) || 0));
    var h = Math.floor(s / 3600);
    var m = Math.floor((s % 3600) / 60);
    var r = s % 60;
    if (h > 0) return h + "h " + pad2(m) + "m";
    if (m > 0) return m + "m " + pad2(r) + "s";
    return r + "s";
  }

  function fmtClock(tsSec, withDate) {
    var t = Number(tsSec);
    if (!isFinite(t) || t <= 0) return "—";
    if (t < 1000000000) return fmtDuration(Math.round(t));
    var d = new Date(t * 1000);
    if (isNaN(d.getTime())) return "—";
    var hm = pad2(d.getHours()) + ":" + pad2(d.getMinutes()) + ":" + pad2(d.getSeconds());
    return withDate ? (pad2(d.getMonth() + 1) + "-" + pad2(d.getDate()) + " " + hm) : hm;
  }

  function parseCsvListEntries(csvLines, filterEmptyCsv) {
    var all = [], visible = [], empty = [];
    for (var i = 0; i < csvLines.length; i++) {
      var parts = csvLines[i].slice(4).split("|");
      var nm = parts[0];
      var r = num(parts[1], 0);
      var item = { name: nm, rows: r };
      all.push(item);
      if (r <= 1) empty.push(item);
      if (!filterEmptyCsv || r > 1) visible.push(item);
    }
    return { all: all, visible: visible, empty: empty };
  }

  function parseCsvPoints(rows, cellSeries, fallbackSeries) {
    var series = (cellSeries === 1 || cellSeries === 2)
      ? cellSeries
      : (fallbackSeries === 1 ? 1 : 2);
    var out = [];
    for (var i = 0; i < rows.length; i++) {
      var c = rows[i].split(",");
      var s0 = String(c[0] || "").trim(), s1 = String(c[1] || "").trim(), s2 = String(c[2] || "").trim();
      if (!/^[0-9]+(\.[0-9]+)?$/.test(s0) || !/^[0-9]+$/.test(s1) || !/^[0-9]+$/.test(s2)) continue;
      if (Number(s2) <= 0) continue;
      var vb = num(c[2], 0);
      var ib = Math.abs(num(c[3], 0));
      out.push({
        ts: num(c[0], 0),
        soc: num(c[1], 0),
        vbat: vb,
        ibat: ib,
        temp: num(c[4], 0) / 10,
        vbus: num(c[5], 0),
        chgtype: String(c[6] || "").trim(),
        target: num(c[7], 0),
        note: c.length > 8 ? c.slice(8).join(",").trim() : "",
        power: (series * vb * ib) / 1000000
      });
    }
    return out;
  }

  function getSeriesVal(pt, key) {
    if (key === "power") return pt.power;
    if (key === "current") return pt.ibat;
    if (key === "temp") return pt.temp;
    if (key === "soc") return pt.soc;
    return pt.vbat / 1000;
  }

  function niceCeil(v, steps) {
    for (var i = 0; i < steps.length; i++) { if (v <= steps[i]) return steps[i]; }
    var m = steps[steps.length - 1];
    return Math.ceil(v / m) * m;
  }

  // 温度轴按 20℃ 档位吸附，避免小幅温升被拉满整个高度
  function tempBucketDomain(points) {
    var lo = Infinity, hi = -Infinity;
    for (var i = 0; i < points.length; i++) {
      var v = points[i].temp;
      if (v < lo) lo = v;
      if (v > hi) hi = v;
    }
    if (!isFinite(lo) || !isFinite(hi)) return { lo: 20, hi: 60 };
    var a2 = Math.floor(lo / 20) * 20, b2 = Math.ceil(hi / 20) * 20;
    if (b2 - a2 < 20) b2 = a2 + 20;
    return { lo: a2, hi: b2 };
  }

  function friendlyNote(note) {
    var raw = String(note || "").trim();
    if (!raw) return "";
    var out = [];
    if (C.NOTE_EVENT_MAP[raw]) {
      return C.NOTE_EVENT_MAP[raw];
    }
    for (var k in C.NOTE_EVENT_MAP) {
      if (C.NOTE_EVENT_MAP.hasOwnProperty(k) && raw.indexOf(k) === 0 && (raw.length === k.length || /[\s:(]/.test(raw.charAt(k.length)))) {
        out.push(C.NOTE_EVENT_MAP[k]);
        break;
      }
    }
    var mAdsp = /^adsp_assist\s+ceil=(\d+)/.exec(raw);
    if (mAdsp) return "ADSP 温控上限 " + mAdsp[1] + " mA";
    var mAdj = /adj=(-?\d+)/.exec(raw);
    var mErr = /err=(-?\d+)/.exec(raw);
    if (mAdj) {
      var aNum = Number(mAdj[1]);
      if (aNum === 1) out.push("升流调节");
      else if (aNum === -1) out.push("降流调节");
      else if (aNum === 0) out.push("维持稳定");
      else out.push("每拍调整 " + (aNum > 0 ? "+" : "") + aNum + "%");
    }
    if (mErr) out.push("电压误差 " + mErr[1] + " mV");
    if (out.length) return out.join(" · ");
    return raw;
  }

  function formatEffShutdown(d) {
    var s = d || {};
    var eff = num(s.UV_EFF_SHUTDOWN_MV, 0);
    if (eff <= 0) eff = num(s.UV_VBAT_UV_MV, 0);
    if (eff <= 0) return "—";
    var uv = getUvInfo(s);
    if (uv.active) return eff + " mV · 已解容";
    return eff + " mV";
  }

  function formatOrigDdrc(d) {
    var s = d || {};
    var v0 = num(s.UV_ORIG_VBAT0_MV, 0);
    var v1 = num(s.UV_ORIG_VBAT1_MV, 0);
    if (v0 > 0 && v1 > 0) return v0 + " / " + v1 + " mV";
    var f0 = num(s.UV_FRESH_V0_MV, 0);
    var f1 = num(s.UV_FRESH_V1_MV, 0);
    if (f0 > 0 && f1 > 0) return f0 + " / " + f1 + " mV";
    if (v0 > 0) return v0 + " mV";
    return "—";
  }

  function formatBattCapacity(d) {
    var s = d || {};
    var realFcc = num(s.BATT_REAL_FCC, 0);
    var dispFcc = num(s.BATT_FCC, 0);
    var fcc = realFcc > 0 ? realFcc : dispFcc;
    var hasFcc = fcc > 0;
    var rmRaw = s.BATT_RM;
    var rmNum = Number(rmRaw);
    var hasRm = rmRaw !== undefined && rmRaw !== "" && isFinite(rmNum) && rmNum >= 0 && (rmNum > 0 || hasFcc);
    if (!hasRm && !hasFcc) return "—";
    return (hasRm ? String(Math.round(rmNum)) : "—") + " / " + (hasFcc ? (Math.round(fcc) + " mAh") : "—");
  }

  function formatBattCycle(d) {
    var s = d || {};
    var ccRaw = s.BATT_CYCLE;
    var ccNum = Number(ccRaw);
    var hasCc = ccRaw !== undefined && ccRaw !== "" && isFinite(ccNum) && ccNum >= 0;
    var ddrcRaw = s.DEEP_DISCHG_COUNTS;
    var ddrcNum = Number(ddrcRaw);
    var hasDdrc = ddrcRaw !== undefined && ddrcRaw !== "" && isFinite(ddrcNum) && ddrcNum >= 0;
    if (!hasCc && !hasDdrc) return "—";
    return (hasCc ? (Math.round(ccNum) + " 次") : "—") + " / " + (hasDdrc ? String(Math.round(ddrcNum)) : "—");
  }

  function isActiveChargePhase(ph) {
    return ph === "engaged" || ph === "cv_only" || ph === "hard_red" ||
      ph === "emerg" || ph === "adsp_assist" || ph === "waiting_hv";
  }

  return {
    num: num,
    valOr: valOr,
    pad2: pad2,
    isSafeDir: isSafeDir,
    isValidCsvName: isValidCsvName,
    parseKV: parseKV,
    isCmdOk: isCmdOk,
    splitPipe: splitPipe,
    canUseSvoocAccel: canUseSvoocAccel,
    liveProtoName: liveProtoName,
    getPolicy: getPolicy,
    getUvInfo: getUvInfo,
    describeUvStatus: describeUvStatus,
    formatCmdError: formatCmdError,
    parseFullStat: parseFullStat,
    parseWarmStat: parseWarmStat,
    parsePdoStat: parsePdoStat,
    parseSvoocStat: parseSvoocStat,
    parseTfgStat: parseTfgStat,
    parsePpsUnlockStat: parsePpsUnlockStat,
    describeShellInject: describeShellInject,
    describeTimerReset: describeTimerReset,
    ladderStateText: ladderStateText,
    formatHhmm: formatHhmm,
    parseHhmmPair: parseHhmmPair,
    formatFieldValue: formatFieldValue,
    tuningCfgSig: tuningCfgSig,
    validateConfBeforeSave: validateConfBeforeSave,
    filterLogLines: filterLogLines,
    advSessionKey: advSessionKey,
    advStatusKey: advStatusKey,
    fmtMwToW: fmtMwToW,
    resolveAdvPowerMw: resolveAdvPowerMw,
    fmtAdvAdapterLabel: fmtAdvAdapterLabel,
    fmtDuration: fmtDuration,
    fmtClock: fmtClock,
    parseCsvListEntries: parseCsvListEntries,
    parseCsvPoints: parseCsvPoints,
    getSeriesVal: getSeriesVal,
    niceCeil: niceCeil,
    tempBucketDomain: tempBucketDomain,
    friendlyNote: friendlyNote,
    formatEffShutdown: formatEffShutdown,
    formatOrigDdrc: formatOrigDdrc,
    formatBattCapacity: formatBattCapacity,
    formatBattCycle: formatBattCycle,
    isActiveChargePhase: isActiveChargePhase
  };
});
