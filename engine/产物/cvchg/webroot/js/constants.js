/* cvchg WebUI 纯常量与元数据定义（无 DOM / 无 Bridge 依赖，支持浏览器与 node --test） */
(function (root, factory) {
  var api = factory();
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  } else {
    root.CVCHG = root.CVCHG || {};
    root.CVCHG.constants = api;
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var DEFAULT_MODULE_DIR = "/data/adb/modules/cvchg";
  var POLL_MS = 2500;
  var LIVE_CSV_REFRESH_MS = 12000;
  var LIVE_CSV_WAIT_MS = 3000;
  var OP_TIMEOUT_MS = 25000;
  var CSV_NAME_RE = /^cvchg-run-[0-9]{1,20}\.csv(\.gz)?$/;

  var PROTO_MAP = {
    "0": "未接入",
    "1": "USB SDP",
    "2": "USB CDP",
    "4": "DCP 5V",
    "6": "PD (不接管)",
    "8": "PPS",
    "13": "VOOC",
    "14": "SVOOC",
    "15": "UFCS"
  };

  var PHASE_MAP = {
    engaged:          { text: "模块接管", cls: "ok" },
    cv_only:          { text: "恒压调节", cls: "ok" },
    adsp_assist:      { text: "ADSP 温控解限", cls: "ok" },
    terminated:       { text: "满充待拔线", cls: "ok" },
    done_full:        { text: "满充待拔线", cls: "ok" },
    waiting_plug:     { text: "等待插电", cls: "" },
    boot_delay:       { text: "启动缓冲", cls: "warn" },
    hard_red:         { text: "红线降流", cls: "warn" },
    emerg:            { text: "急降保护", cls: "warn" },
    bus_drop:         { text: "掉 5V 释放", cls: "warn" },
    drop_latched:     { text: "掉 5V 熔断", cls: "warn" },
    high_temp:        { text: "高温交还原厂", cls: "warn" },
    low_temp:         { text: "低温交还原厂", cls: "warn" },
    bypass:           { text: "系统旁路供电", cls: "warn" },
    unsupported:      { text: "原厂供电 (未接管)", cls: "offline" },
    no_cap:           { text: "功率未识别 (未接管)", cls: "offline" },
    failsafe:         { text: "FAILSAFE 锁存", cls: "danger" },
    failsafe_latched: { text: "过压熔断 (原厂)", cls: "danger" },
    stopped:          { text: "服务已停用", cls: "offline" },
    waiting_hv:       { text: "5V 原厂涓流 (未升压)", cls: "offline" },
    idle:             { text: "待机", cls: "offline" }
  };

  var ERR_MAP = {
    cvchg_not_loaded: "cvchg 内核模块未加载",
    invalid_temp_bounds: "高温退回阈值无效：需满足 30°C ≤ 恢复 < 退回 ≤ 49.5°C",
    invalid_value: "参数超出安全校验范围，请检查输入",
    fv_lt_setpoint: "FV 节点上限 FV_TARGET 不能小于恒压目标 SETPOINT",
    pps_sp_needs_ladder: "关闭阶梯钩子前，请先降低 PPS_SETPOINT 至本机无钩子安全上限以内",
    write_failed: "写入配置或节点失败",
    lock_busy: "配置文件正被占用，请稍后重试",
    not_found: "目标文件不存在",
    invalid_filename: "无效的记录文件名",
    csv_in_use: "当前记录正在写入中，请先停止充电接管后再删除",
    delete_failed: "删除记录文件失败",
    mkdir_failed: "创建 Download 导出目录失败",
    copy_failed: "导出复制失败",
    no_ksu: "未检测到 KernelSU WebUI 环境",
    unknown_key: "未知配置键名",
    invalid_arg: "命令参数无效",
    unknown_cmd: "未知后端命令",
    timeout: "命令执行超时，请稍后重试",
    spawn_error: "后台命令启动失败",
    service_start_failed: "启动控制服务失败，请查看运行日志",
    all_protocols_disabled: "至少保留一种快充协议，不能同时关闭 UFCS / VOOC / PPS",
    use_set_conf: "请通过配置开关修改内核钩子，禁止直接启用内核节点",
    controller_running: "充电中请先停止接管",
    uv_conflict_module: "检测到独立解容模块 (uvctl / uv2800) 已启用，当前功能已自动停用",
    uv_unsupported_device: "当前设备不支持关机电压解容（缺少硅碳电池欠压表或控制节点）",
    uv_target_out_of_range: "目标关机电压超出本机安全范围",
    uv_low_voltage: "当前电池电压偏低，提高或关闭解容可能触发欠压关机，请先充电后再操作",
    uv_voltage_unavailable: "暂无法读取当前电池电压，为防触发欠压关机已拦截本次操作"
  };

  var CSV_SERIES_META = [
    { key: "power",   label: "功率", unit: "W",  color: "var(--coui-primary)", dec: 1 },
    { key: "current", label: "电流", unit: "mA", color: "var(--coui-curr)",    dec: 0 },
    { key: "temp",    label: "温度", unit: "°C", color: "var(--coui-amber)",   dec: 1 },
    { key: "soc",     label: "SOC",  unit: "%",  color: "var(--coui-soc)",     dec: 0 },
    { key: "vbat",    label: "电压", unit: "V",  color: "var(--coui-green)",   dec: 3 }
  ];

  // Tab 1 参数调优全部数值表单字段定义：[confKey, inputId, label, scale, defaultVal, isHv]
  var FORM_FIELDS = [
    ["THERMAL_TARGET",          "inThermalTarget",      "目标平衡温度",             10, 450,   false],
    ["DERATE_FLOOR_MA",         "inThermalFloor",       "温控最低电流",             1,  910,   false],
    ["NIGHT_THERMAL_TARGET",    "inNightThermalTarget", "夜间目标温度",             10, 380,   false],
    ["SHELL_TEMP_INJECT_VAL",   "inShellInjectVal",     "自定义注入壳温",           10, 360,   false],
    ["ENGAGE_MAX_TEMP",         "inEngageMaxTemp",      "退回阈值 MAX_TEMP",        10, 495,   false],
    ["ENGAGE_RESUME_TEMP",      "inEngageResumeTemp",   "恢复阈值 RESUME_TEMP",     10, 475,   false],
    ["UFCS_CAP_MAX",            "inCapMax",             "UFCS_CAP_MAX",             1,  9100,  false],
    ["PPS_CAP_MAX",             "inPpsCapMax",          "PPS_CAP_MAX",              1,  5000,  false],
    ["SVOOC_CAP_MAX",           "inSvoocCapMax",        "SVOOC_CAP_MAX",            1,  9100,  false],
    ["SOC_CV_ONLY",             "inSocCv",              "SOC_CV_ONLY",              1,  85,    false],
    ["MAX_REENGAGE",            "inMaxReengage",        "MAX_REENGAGE",             1,  3,     false],
    ["TIMER_RESET_INTERVAL",    "inTrInterval",         "TIMER_RESET_INTERVAL",     1,  180,   false],
    ["TIMER_RESET_SOC",         "inTrSoc",              "TIMER_RESET_SOC",          1,  80,    false],
    ["TIMER_RESET_MAX",         "inTrMax",              "TIMER_RESET_MAX",          1,  8,     false],
    ["TIMER_RESET_PULSE_MS",    "inTrPulse",            "TIMER_RESET_PULSE_MS",     1,  2000,  false],
    ["TIMER_RESET_VBAT_MARGIN", "inTrMargin",           "TIMER_RESET_VBAT_MARGIN",  1,  25,    false],
    ["TERM_CURR",               "inTermCurr",           "TERM_CURR",                1,  1100,  false],
    ["TERM_SOC",                "inTermSoc",            "TERM_SOC",                 1,  100,   false],
    ["FULL_HOOK_MAX_TEMP",      "inFullHookTemp",       "FULL_HOOK_MAX_TEMP",       10, 495,   false],
    ["LADDER_MV_MARGIN",        "inLadderMargin",       "LADDER_MV_MARGIN",         1,  15,    false],
    ["RAMP_COARSE_MA",          "inRampCoarse",         "RAMP_COARSE_MA",           1,  500,   false],
    ["TERM_COUNT",              "inTermCount",          "TERM_COUNT",               1,  3,     false],
    ["GAUGE_RATE",              "inGaugeRate",          "GAUGE_RATE",               1,  1000,  false],
    ["VOTABLE_DIV",             "inVotableDiv",         "VOTABLE_DIV",              1,  1,     false],
    ["SETPOINT",                "inSetpoint",           "SETPOINT",                 1,  4560,  true],
    ["PPS_SETPOINT",            "inPpsSetpoint",        "PPS_SETPOINT",             1,  4550,  true],
    ["FV_TARGET",               "inFvTarget",           "FV_TARGET",                1,  4560,  true],
    ["WARN_ZONE",               "inWarnZone",           "WARN_ZONE",                1,  4500,  true],
    ["STOP_ZONE",               "inStopZone",           "STOP_ZONE",                1,  4530,  true],
    ["VOLT_MAX",                "inVoltMax",            "VOLT_MAX",                 1,  4565,  true],
    ["HARD_RED",                "inHardRed",            "HARD_RED",                 1,  4570,  true],
    ["FAILSAFE",                "inFailsafe",           "FAILSAFE",                 1,  4575,  true],
    ["FAILSAFE_HOLD_TICKS",     "inFsHold",             "FAILSAFE_HOLD_TICKS",      1,  3,     true],
    ["FAILSAFE_RECOVER_MV",     "inFsRecover",          "FAILSAFE_RECOVER_MV",      1,  4200,  true]
  ];

  // Tab 1 全部配置开关：[confKey, switchId, defaultVal]（随右上角应用统一提交保存）
  var SWITCH_FIELDS = [
    ["UFCS_ENABLE",          "ufcsSwitch",         1],
    ["VOOC_ENABLE",          "voocSwitch",         1],
    ["PPS_ENABLE",           "ppsSwitch",          1],
    ["PPS_55W_UNLOCK",       "pps55wSwitch",       0],
    ["TIMER_RESET_ENABLE",   "timerResetSwitch",   1],
    ["SHELL_TEMP_INJECT",    "shellInjectSwitch",  1],
    ["BYPASS_FORCE_BUCK",    "bypassBuckSwitch",   0],
    ["LADDER_HOOK_ENABLE",   "ladderSwitch",       1],
    ["FULL_HOOK_ENABLE",     "fullHookSwitch",     1],
    ["NIGHT_THERMAL_ENABLE", "nightThermalSwitch", 0],
    ["UV_UNLOCK_ENABLE",     "uvUnlockSwitch",     0],
    ["UV_NO_SUPER_PS",       "uvNoSuperPsSwitch",  1]
  ];

  var TR_KEYS = {
    TIMER_RESET_INTERVAL: 1,
    TIMER_RESET_SOC: 1,
    TIMER_RESET_MAX: 1,
    TIMER_RESET_PULSE_MS: 1,
    TIMER_RESET_VBAT_MARGIN: 1
  };

  var PID_KEYS = {
    TERM_CURR: 1,
    TERM_SOC: 1,
    FULL_HOOK_MAX_TEMP: 1,
    LADDER_MV_MARGIN: 1,
    RAMP_COARSE_MA: 1,
    TERM_COUNT: 1,
    GAUGE_RATE: 1,
    VOTABLE_DIV: 1
  };

  var NOTE_EVENT_MAP = {
    BUS_DROP:          "掉 5V 释放",
    HARD_RED:          "硬红线降流",
    EMERG:             "急降保护",
    FAILSAFE:          "FAILSAFE 过压锁存",
    FAILSAFE_HOLD:     "FAILSAFE 锁存保持",
    FAILSAFE_RECOVER:  "FAILSAFE 解锁恢复",
    FAILSAFE_BREAKER:  "过压熔断交还原厂",
    SOFT_CAP_LOCK:     "过压上限收敛",
    CV_ONLY:           "进入恒压区",
    TIMER_START:       "开始 Timer Reset",
    TIMER_DONE:        "Timer Reset 完成",
    TIMER_RESET:       "触发 Timer Reset",
    TR_LATCH:          "伪插拔复位已熔断",
    TR_GRACE_EXIT:     "复位超时回退原厂",
    PROTO_LOST:        "协议掉线重协商",
    LADDER_DEAD:       "阶梯钩子停止改写",
    LADDER_NOHOOK:     "阶梯钩子未注册",
    DONE_FULL_RESUME:  "电量回落恢复接管",
    REENGAGE:          "重新接管",
    "RE-ENGAGE":       "重新接管",
    HIGH_TEMP_RELEASE: "高温退回原厂",
    HIGH_TEMP_HOLD:    "高温保持",
    HIGH_TEMP_RESUME:  "高温恢复",
    LOW_TEMP_RELEASE:  "低温退回原厂",
    LOW_TEMP_HOLD:     "低温保持",
    LOW_TEMP_RESUME:   "低温恢复",
    HIGH_R_MODE:       "高内阻保守模式",
    ADSP_RELEASE:      "ADSP 释放交还原厂",
    TERMINATE:         "满充终止",
    TERMINATE_TAIL:    "满充收尾交还原厂",
    PLC_BYPASS:        "旁路供电交还原厂",
    PLC_RESUME:        "旁路结束恢复接管",
    TFG_PROTECT:       "保护板过温降流",
    CP_HEADROOM:       "电荷泵压差降流",
    HW_TRIP:           "硬件过压跳脱降流",
    PPS_MOS_WD:        "PPS 看门狗释放",
    stock_tail:        "原厂收尾续录",
    stock:             "原厂供电续录",
    ENGAGE:            "开始接管"
  };

  var TAB_NAMES = ["overview", "tuning", "diag"];
  var TAB_IDS = ["tab-overview", "tab-tuning", "tab-diag"];

  var TP_ITEM_H = 42;
  var TP_CYCLES = 7;
  var TP_MID_CYCLE = 3;
  var TP_PRESETS = {
    inNightStart: ["22:00", "22:30", "23:00", "23:30", "00:00"],
    inNightEnd:   ["06:00", "06:30", "07:00", "07:30", "08:00"]
  };

  return {
    DEFAULT_MODULE_DIR: DEFAULT_MODULE_DIR,
    POLL_MS: POLL_MS,
    LIVE_CSV_REFRESH_MS: LIVE_CSV_REFRESH_MS,
    LIVE_CSV_WAIT_MS: LIVE_CSV_WAIT_MS,
    OP_TIMEOUT_MS: OP_TIMEOUT_MS,
    CSV_NAME_RE: CSV_NAME_RE,
    PROTO_MAP: PROTO_MAP,
    PHASE_MAP: PHASE_MAP,
    ERR_MAP: ERR_MAP,
    CSV_SERIES_META: CSV_SERIES_META,
    FORM_FIELDS: FORM_FIELDS,
    SWITCH_FIELDS: SWITCH_FIELDS,
    TR_KEYS: TR_KEYS,
    PID_KEYS: PID_KEYS,
    NOTE_EVENT_MAP: NOTE_EVENT_MAP,
    TAB_NAMES: TAB_NAMES,
    TAB_IDS: TAB_IDS,
    TP_ITEM_H: TP_ITEM_H,
    TP_CYCLES: TP_CYCLES,
    TP_MID_CYCLE: TP_MID_CYCLE,
    TP_PRESETS: TP_PRESETS
  };
});
