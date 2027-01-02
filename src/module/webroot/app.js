/* oplus battery kit - WebUI
 * 全部数据来自 obk 的 --json 输出，界面不做任何本地推断。
 */
'use strict';

const MOD  = '/data/adb/modules/cvchg';
const OBK  = MOD + '/bin/obk --profiles ' + MOD + '/profiles --root /data/obk';
const POLL = 4000;
const KEEP = 150;
const CELL_SERIES = 2; /* Ace 6: 2S 双电芯；obk vbat 是单电芯，current 是串联电流 */
const ENGINE_TTL = 30000; /* 引擎状态最短重读间隔（ms），刷新/操作前会强制重读 */
const SLOW_EVERY = 5;     /* 每 N 次 tick 才读一次 dmesg（约 10 秒），其余 tick 复用缓存 */
const SYS_TTL = 15000;     /* 系统页/日志页缓存有效期：15 秒内切回不重复跑 root shell */
const CVLOG_TTL = 10000;   /* 恒压守护日志缓存有效期（ms） */
const M_NODES = '__CK_NODES_7f3__';
const M_SLOW = '__CK_SLOW_7f3__';
const M_VER = '__CK_VER_7f3__';
const M_SYS = '__CK_SYSLOG_7f3__';

/* ------------------------------------------------------------ 执行层 -- */

let seq = 0;
function shell(cmd) {
  return new Promise((resolve) => {
    if (typeof ksu === 'undefined' || !ksu.exec) {
      resolve({ code: -1, stdout: '', stderr: '当前环境没有提供命令执行接口' });
      return;
    }
    const cb = '__obk_cb_' + (seq++);
    window[cb] = (code, stdout, stderr) => {
      delete window[cb];
      resolve({ code: Number(code), stdout: stdout || '', stderr: stderr || '' });
    };
    try {
      ksu.exec(cmd, '{}', cb);
    } catch (e) {
      delete window[cb];
      resolve({ code: -1, stdout: '', stderr: String(e) });
    }
  });
}

async function obk(args) { return shell(OBK + ' ' + args); }

/* 会改动配置或分区的操作排队执行，连点几个开关也按顺序逐个生效 */
let chain = Promise.resolve();
function exclusive(fn) {
  const p = chain.then(fn);
  chain = p.catch(() => {});
  return p;
}

/* 拼进 root shell 之前的白名单校验。
   使用者本身即 root，这里不是权限边界，而是防止一个非法字符
   静默改写配置或执行到别的命令上。 */
const SAFE_ID  = /^[A-Za-z0-9_]{1,48}$/;
const SAFE_NUM = /^-?\d{1,12}$/;
function okId(v)  { return typeof v === 'string' && SAFE_ID.test(v); }
function okNum(v) { return typeof v === 'string' && SAFE_NUM.test(v); }

async function obkJson(args) {
  const r = await obk('--json ' + args);
  if (r.code !== 0 && !r.stdout.trim()) return null;
  try { return JSON.parse(r.stdout); } catch (e) { return null; }
}

/* 只读配置用：命令返回 0 且输出是 JSON 对象才算读取成功。
   obkJson 会把失败吞成 null，而“空配置 {}”本身是合法结果，
   这里必须能把“读到空配置”和“根本没读到”分开，避免保存时误清空。 */
async function obkJsonStrict(args) {
  const r = await obk('--json ' + args);
  if (r.code !== 0) return null;
  const out = String(r.stdout || '').trim();
  if (!out) return null;
  try {
    const j = JSON.parse(out);
    return (j && typeof j === 'object' && !Array.isArray(j)) ? j : null;
  } catch (e) { return null; }
}

/* ------------------------------------------------------------ 工具 ---- */

const $  = (s) => document.querySelector(s);
const $$ = (s) => Array.from(document.querySelectorAll(s));

function el(tag, cls, txt) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (txt !== undefined && txt !== null) n.textContent = txt;
  return n;
}

let toastTimer = null;
function toast(msg) {
  const t = $('#toast');
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, 2600);
}

function confirmBox(title, body) {
  return new Promise((resolve) => {
    $('#modal-title').textContent = title;
    $('#modal-body').textContent = body;
    $('#modal').hidden = false;
    const box = document.querySelector('.modal-box');
    if (box) box.focus();
    let done;
    const onKey = (ev) => { if (ev.key === 'Escape') { ev.preventDefault(); if (done) done(false); } };
    document.addEventListener('keydown', onKey);
    done = (v) => {
      document.removeEventListener('keydown', onKey);
      $('#modal').hidden = true;
      $('#modal-yes').onclick = null;
      $('#modal-no').onclick = null;
      resolve(v);
    };
    $('#modal-yes').onclick = () => done(true);
    $('#modal-no').onclick  = () => done(false);
  });
}

/* 只有一个确定按钮的提示 */
async function noticeBox(title, body) {
  $('#modal-no').hidden = true;
  await confirmBox(title, body);
  $('#modal-no').hidden = false;
}

const num = (v) => (typeof v === 'number' && v > -1000000 ? v : null);
/* obk 用 -1 表示读不到；电流与温度本身可以为负，用 signed 区分 */
const fmt = (v, unit, scale, signed) => {
  const n = num(v);
  if (n === null) return '--';
  if (!signed && n < 0) return '--';
  if (signed && n === -1) return '--';
  const x = scale ? n / scale : n;
  return (scale ? x.toFixed(1) : String(x)) + (unit || '');
};
const absOr = (v) => {
  const n = num(v);
  if (n === null || n === -1) return null;
  return Math.abs(n);
};

/* ------------------------------------------------------------ 状态 ---- */

const S = {
  status: null,
  detect: null,
  sections: [],
  dtbo: {},        /* prof list 的整体信息：是否原厂内容、基线来源、是否处于已还原状态 */
  cfg: {},
  def: {},
  ut: { ENABLE: '1', SCREEN_RELAX: '0', THERMAL_RELAX: '0',
        STOP_HORAE: '0', BATT_TEMP_LIMIT: '45', USB_TEMP_LIMIT: '50' },
  pending: {},     /* 界面上拨动过、还没写入的开关 */
  busy: {},        /* 正在执行的运行时开关，值是目标状态 */
  gen: 0,          /* 每次改动或读取都加一，用来丢弃过期的读取结果 */
  series: { input: [], power: [], current: [], voltage: [], temp: [] },
  chartKey: 'power',
  timer: null,
  tickReq: null,       /* 进行中的 tick Promise；有它就复用，避免定时器叠加 */
  ticking: false,
  tickN: 0,            /* tick 计数，决定哪一次顺带读 dmesg */
  slow: {},            /* 最近一次 dmesg 结果（WIRED/cp_vin/cp_work_mode/PPS 日志），每个 tick 合并进状态 */
  rawStatus: null,     /* 最近一次 batt status + USB/oplus 节点（不含 dmesg），补读后据此重算 */
  slowReq: null,
  obkRc: 0,            /* 首屏 obk 调用的返回码，用来判断模块程序是否可执行 */
  view: 'monitor',     /* 当前标签页；只有监控页轮询 */
  sectionsReq: null,   /* 功能页数据在途请求，避免后台加载与进页重复执行 */
  utReq: null,
  utLoaded: false,     /* 运行时解限配置是否已成功读取 */
  aboutLoaded: false,  /* 关于页版本信息是否已读取 */
  engine: null,        /* engine-status.sh 解析结果；ok=false 表示读取失败或输出无效 */
  engineAt: 0,         /* 上次引擎状态读取时间戳 */
  sysReq: null,        /* 系统页在途请求 */
  sysLoadedAt: 0,      /* 系统页上次成功加载时间 */
  cvLogReq: null,      /* 恒压日志在途请求 */
  cvLogLoadedAt: 0,    /* 恒压日志上次成功加载时间 */
  sectionsLoaded: false,
  cfgLoaded: false,    /* 最近一次 cfg get 是否读取成功；失败时保留上次成功的值 */
  defLoaded: false,    /* 最近一次 cfg defaults 是否读取成功 */
  cfgTried: false,     /* 是否已尝试过读取恒压配置（区分“还没读”和“读失败”） */
  cfgGen: 0,           /* 恒压配置读取序号，丢弃过期的读取结果 */
};

/* ------------------------------------------------------------ 监控 ---- */

const METRICS = [
  { k: 'vbat_mv',    t: '电池组电压（2S）', u: 'mV', calc: (s) => { const v = num(s.vbat_mv); return (v && v > 0) ? v * CELL_SERIES : null; }, fix: 0 },
  { k: 'current_ma', t: '串联电流',   u: 'mA', calc: (s) => absOr(s.current_ma), fix: 0 },
  { k: 'power',      t: '电池功率（2S 估算）', u: 'W', calc: (s) => {
      const v = num(s.vbat_mv), i = absOr(s.current_ma);
      return (v && v > 0 && i !== null) ? (v * i * CELL_SERIES) / 1e6 : null; }, fix: 2 },
  { k: 'temp_dc',    t: '温度',   u: '°C', calc: (s) => {
      const n = num(s.temp_dc); return (n === null || n <= -1000) ? null : n / 10; }, fix: 1 },
  { k: 'fcc',        t: '满充容量（串联）', u: 'mAh' },
  { k: 'rm',         t: '剩余容量（串联）',   u: 'mAh' },
  { k: 'cycle_count',t: '循环',   u: '' },
  { k: 'vbat_uv',    t: '电池组关机电压（2S）', u: 'mV', calc: (s) => { const v = num(s.vbat_uv); return (v && v > 0) ? v * CELL_SERIES : null; }, fix: 0 },
];

/* 指标格子只在第一次（或容器被清空后）建节点，之后只改文本，避免每 2 秒重建 8 个 DOM 块 */
let metricNodes = null;
function metricText(m, s) {
  if (m.calc) {
    const x = m.calc(s);
    return x === null ? '--' : x.toFixed(m.fix === undefined ? 1 : m.fix);
  }
  return fmt(s[m.k], '', m.scale);
}

function renderMetrics(s) {
  const box = $('#metrics');
  if (!box) return;
  if (!metricNodes || metricNodes.length !== METRICS.length || box.childElementCount !== METRICS.length) {
    box.textContent = '';
    metricNodes = METRICS.map((m) => {
      const c = el('div', 'cell');
      c.appendChild(el('u', null, m.t));
      const b = el('b');
      b.appendChild(document.createTextNode(''));
      if (m.u) b.appendChild(el('i', null, m.u));
      c.appendChild(b);
      box.appendChild(c);
      return b.firstChild;
    });
  }
  METRICS.forEach((m, i) => {
    const v = metricText(m, s);
    if (metricNodes[i].nodeValue !== v) metricNodes[i].nodeValue = v;
  });
}

/* 限流来自哪一路投票。认不出的直接显示原名，便于反馈 */
const VOTER = {
  BCC_VOTER: '恒压守护', BASE_MAX_VOTER: '机型上限', STEP_VOTER: '充电曲线',
  BATT_TEMP_VOTER: '电池温度', COOL_DOWN_VOTER: '系统温控', CABLE_MAX_VOTER: '线材',
  ADAPTER_IMAX_VOTER: '充电器', IMP_VOTER: '线路阻抗', SLOW_CHG_VOTER: '慢充设置',
  BATT_BAL_VOTER: '电池均衡', BATT_SOC_VOTER: '电量', LIMIT_FCL_VOTER: '限流策略',
  HIDL_VOTER: '系统/HIDL', SPEC_VOTER: '规格上限', PD_PDO_ICL_VOTER: '充电器 PDO',
  MAX_VOTER: '最大上限', DEBUG_FORCE_CLIENT: '运行时强制：取剩余票最小值',
};

function protocolOf(s) {
  const ss = String(s.session || '').toLowerCase();
  const p = num(s.cpa_power) || 0;
  if (ss === 'ufcs') return p >= 60000 ? 'UFCS-oplus' : 'UFCS';
  if (ss === 'pps') return 'PPS';
  if (ss === 'svooc') return 'SVOOC-oplus';
  if (ss === 'vooc') return 'VOOC-oplus';
  const raw = String(s.usb_type || s.type || '');
  const m = raw.match(/\[([A-Z0-9_]+)\]/);
  const sel = (m ? m[1] : raw).toUpperCase();
  if (sel.includes('PPS')) return 'PD/PPS';
  if (sel.includes('PD')) return 'PD';
  if (sel.includes('DCP') || sel.includes('CDP') || sel.includes('HVDCP')) {
    if (p >= 40000) return 'SVOOC-oplus';
    if (p >= 20000 && p < 27000) return 'VOOC-oplus';
    if (p >= 15000) return 'QC';
    return 'DCP';
  }
  return sel || '未知';
}



function inputPower(s) {
  /* 只有 PD/QC/PPS 的输入读数可用；UFCS/VOOC/SVOOC 直充不读取（实测 WIRED/USB 均为噪声） */
  if (s.usb_online !== 1) return null;
  const pr = protocolOf(s);
  if (pr === 'UFCS' || pr === 'UFCS-oplus' || pr === 'VOOC-oplus' || pr === 'SVOOC-oplus') return null;
  if (pr !== 'PD' && pr !== 'QC' && pr !== 'PPS' && pr !== 'PD/PPS') return null;
  const on = num(s.wired_online), wi = num(s.wired_ibus), wv = num(s.wired_vbus);
  /* WIRED 的 ibus 在 PPS/电荷泵下可能不是 mA（常见值 6/9），<100 视为噪声，不能用来算功率 */
  if (on === 1 && wi >= 100 && wv > 0) return { w: (wi * wv) / 1e6, v: wv / 1e3, i: wi / 1e3 };
  const uv = num(s.voltage_now), ui = num(s.current_now);
  const batMa = absOr(s.current_ma);
  if (pr === 'PPS' && uv > 0 && batMa !== null && batMa > 0) {
    /* PPS + 2S 直充/电荷泵：输入约等于 VBUS × 电池侧串联电流；标注估算，避免用 WIRED 噪声算成 0.1W */
    const v = uv / 1e6, i = batMa / 1e3;
    return { w: v * i, v: v, i: i, est: true };
  }
  if (uv && uv > 0 && ui !== null && ui > 0) return { w: (uv * ui) / 1e12, v: uv / 1e6, i: ui / 1e6 };
  return null;
}

function limitInfo(s) {
  /* 合并限流：有 OPLUS 快充会话时用快充限流；否则用 USB 输入限流 */
  if (num(s.limit_ma) > 0) return { ma: s.limit_ma, via: '快充', by: s.limit_by };
  const pr = protocolOf(s);
  if (s.usb_online === 1 && (pr === 'PD' || pr === 'QC' || pr === 'PPS' || pr === 'PD/PPS') && num(s.input_current_limit) > 0) {
    return { ma: num(s.input_current_limit), via: 'USB 输入', by: '' };
  }
  return null;
}

function handshakeOf(s, pr) {
  /* PD/QC: USB PDO + 输入限流；UFCS/PPS/VOOC/SVOOC: OPLUS 协议功率（cpa_power） */
  if (pr === 'PD' || pr === 'QC') {
    const v = num(s.voltage_max), c = num(s.current_max), l = num(s.input_current_limit);
    if (!v || !c) return null;
    const i = (l !== null && l > 0) ? Math.min(c, l) : c;
    return { w: (v * i) / 1e12, text: (v / 1e6).toFixed(0) + 'V/' + (i / 1e6).toFixed(1) + 'A · ' + ((v * i) / 1e12).toFixed(1) + 'W' };
  }
  const p = num(s.adapter_power) || num(s.cpa_power);
  if (p && p > 0) return { w: p / 1000, text: (p / 1000).toFixed(1) + 'W' };
  return null;
}

/* USB / oplus 节点读取（便宜，跟着每次 tick 走），以及 dmesg 读取（贵，单独抽出来）。
   两段都只输出 key=value 行，由 JS 解析；dmesg 只调用一次 dmesg，再从同一份输出里
   分别取 WIRED / cp_vin / cp_work_mode / PPS 日志，避免原来 4 次 dmesg 的开销。 */
const CK_NODE_READ =
  "for f in type usb_type input_current_limit voltage_now current_now voltage_max current_max; do v=$(cat /sys/class/power_supply/usb/$f 2>/dev/null); [ -n \"$v\" ] && echo \"$f=$v\"; done; " +
  "T=$(cat /sys/class/power_supply/usb/temp 2>/dev/null); [ -n \"$T\" ] && echo \"usb_temp=$T\"; " +
  "for f in adapter_power cpa_power protocol_type; do v=$(cat /sys/class/oplus_chg/common/$f 2>/dev/null); [ -n \"$v\" ] && echo \"$f=$v\"; done; " +
  "for f in ppschg_ing ppschg_power fast_charge; do v=$(cat /sys/class/oplus_chg/battery/$f 2>/dev/null); [ -n \"$v\" ] && echo \"$f=$v\"; done";

const CK_DMESG_READ =
  "D=$(dmesg 2>/dev/null); " +
  "W=$(printf '%s\\n' \"$D\" | grep -o 'WIRED\\[[0-9]* [0-9]* [0-9]*' | tail -1 | sed 's/WIRED\\[//'); [ -n \"$W\" ] && echo \"wired=$W\"; " +
  "CP=$(printf '%s\\n' \"$D\" | grep -o 'cp_vin=[0-9]*' | tail -1 | sed 's/cp_vin=//'); [ -n \"$CP\" ] && echo \"cp_vin=$CP\"; " +
  "CM=$(printf '%s\\n' \"$D\" | grep -o 'cp_work_mode=[0-9]*' | tail -1 | sed 's/cp_work_mode=//'); [ -n \"$CM\" ] && echo \"cp_work_mode=$CM\"; " +
  "PL=$(printf '%s\\n' \"$D\" | grep -E 'pdo|adapter max_curr|final max_curr|set PPS power|Itarget=|req_vol=' | tail -n 16 | tr '\\n' '|'); [ -n \"$PL\" ] && echo \"pps_log=$PL\"";

/* 一次 tick 的 shell：obk batt status + 节点读取；只有 withSlow 时才追加 dmesg 段。
   obk 的返回码单独带出来，首屏据此判断模块程序是否可执行（不再额外跑 obk version）。 */
function tickCommand(withSlow) {
  let cmd = OBK + ' --json batt status 2>/dev/null; __ck_rc=$?; ' +
    'echo "' + M_NODES + '"; echo "obk_rc=$__ck_rc"; ' + CK_NODE_READ;
  if (withSlow) cmd += '; echo "' + M_SLOW + '"; ' + CK_DMESG_READ;
  return cmd;
}

function parseNodeLines(text, out) {
  String(text || '').trim().split('\n').forEach((line) => {
    const i = line.indexOf('=');
    if (i > 0) {
      const k = line.slice(0, i), v = line.slice(i + 1);
      out[k] = /^-?\d+$/.test(v) ? Number(v) : v;
    }
  });
  return out;
}

function parseSlow(text) {
  const o = parseNodeLines(text, {});
  if (o.wired) {
    const w = String(o.wired).split(/\s+/).map(Number);
    if (w.length >= 3) { o.wired_online = w[0]; o.wired_ibus = w[1]; o.wired_vbus = w[2]; }
  }
  return o;
}

/* 拆分 tick 的合并输出：JSON 段 / 节点段 / （可选）dmesg 段 */
function parseTickResult(r) {
  const raw = String((r && r.stdout) || '');
  const ni = raw.indexOf(M_NODES);
  const jsonText = ni >= 0 ? raw.slice(0, ni) : raw;
  const rest = ni >= 0 ? raw.slice(ni + M_NODES.length) : '';
  const si = rest.indexOf(M_SLOW);
  const nodeText = si >= 0 ? rest.slice(0, si) : rest;
  const slowText = si >= 0 ? rest.slice(si + M_SLOW.length) : null;
  const nodes = parseNodeLines(nodeText, {});
  const obkRc = nodes.obk_rc;
  delete nodes.obk_rc;
  let s = null;
  const t = jsonText.trim();
  if (t) {
    try {
      const j = JSON.parse(t);
      if (j && typeof j === 'object' && !Array.isArray(j)) s = j;
    } catch (e) { s = null; }
  }
  return { s: s, nodes: nodes, obkRc: obkRc, slow: slowText === null ? null : parseSlow(slowText) };
}

/* PPS/APDO 只读日志解析：驱动日志有记录才显示，没有就 UNKNOWN */
function ppsDiag(s) {
  const logs = String(s.pps_log || '').split('|').filter(Boolean);
  const pdos = {};
  let adapter = null, ppsPower = null, reqVol = null, itarget = null;
  logs.forEach((ln) => {
    let m = ln.match(/pdo\[(\d+)\]: voltage\[(\d+)-(\d+)mV,\s*max current\[(\d+)mA/);
    if (m) pdos[m[1]] = { i: +m[1], vmin: +m[2], vmax: +m[3], imax: +m[4] };
    if ((m = ln.match(/adapter max_curr = (\d+)/))) adapter = +m[1];
    if ((m = ln.match(/final max_curr = (\d+)/)) && adapter === null) adapter = +m[1];
    if ((m = ln.match(/set PPS power to (\d+)/))) ppsPower = +m[1];
    if ((m = ln.match(/Itarget=(\d+)/))) itarget = +m[1];
    if ((m = ln.match(/req_vol=(\d+)/))) reqVol = +m[1];
  });
  const list = Object.values(pdos).sort((a, b) => a.i - b.i);
  const chosen = list.filter((p) => p.vmin <= 11000 && p.vmax >= 11000).sort((a, b) => b.imax - a.imax)[0] || null;
  return { list, adapter, ppsPower, reqVol, itarget, chosen };
}

const STATUS_ZH = { Charging: '充电中', Discharging: '放电中', Full: '已充满', 'Not charging': '未充电', Unknown: '未知' };

const INFO = [
  ['电池型号', (s) => s.battery_type || '--'],
  ['生产日期', (s) => s.manu_date || '--', (s) => !!s.manu_date],
  ['健康度',   (s) => fmt(s.soh, '')],
  ['真实电量', (s) => fmt(s.real_soc, '%')],
  ['深放计数', (s) => fmt(s.deep_dischg, '')],
  ['充电状态', (s) => STATUS_ZH[s.status] || s.status || '--'],
  ['协议 / 握手', (s) => {
    if (s.usb_online !== 1) return '未连接';
    const pr = protocolOf(s);
    const h = handshakeOf(s, pr);
    return h ? pr + ' · ' + h.text : (pr || '--');
  }],
  ['输入', (s) => { const x = inputPower(s); return x ? x.v.toFixed(2) + ' V / ' + x.i.toFixed(2) + ' A · ' + x.w.toFixed(1) + ' W' + (x.est ? '（PPS 估算）' : '') : '--'; }, (s) => !!inputPower(s)],
  ['电池功率（2S 估算）', (s) => { const v = num(s.vbat_mv), i = absOr(s.current_ma); return (v && v > 0 && i !== null) ? ((v * i * CELL_SERIES) / 1e6).toFixed(1) + ' W（估算）' : '--'; }],
  ['电池组电压（2S，原始读数×2）', (s) => { const v = num(s.vbat_mv); return v === null ? '--' : (v * CELL_SERIES) + ' mV（obk vbat_mv ×2）'; }],
  ['电池电流（串联）', (s) => { const i = num(s.current_ma); return i === null ? '--' : i + ' mA'; }],
  ['限流', (s) => { const l = limitInfo(s); if (!l) return '--'; return l.ma + ' mA（' + l.via + (l.by ? ' · ' + (VOTER[l.by] || l.by) : '') + '）'; }, (s) => !!limitInfo(s)],
  ['限流来源', (s) => { const l = limitInfo(s); if (!l) return '--'; return (l.by ? (VOTER[l.by] || l.by) : 'USB 输入限流'); }, (s) => !!limitInfo(s)],
  ['电池温度', (s) => { const n = num(s.temp_dc); return (n === null || n <= -1000) ? '--' : (n / 10).toFixed(1) + ' °C'; }],
  ['尾插温度', (s) => { const n = num(s.usb_temp); if (n === null) return '--'; const c = n > 150 ? n / 10 : n; return c.toFixed(1) + ' °C'; }],
  ['温控状态', (s) => {
    if (s.usb_online !== 1) return '未连接';
    const by = String(s.limit_by || '');
    if (by && /(COOL|TEMP|BTB|EIS|BATT_TEMP)/.test(by)) return '温度类限流介入 · ' + (VOTER[by] || by);
    return '未见温度类限流（来源：' + (by ? (VOTER[by] || by) : 'USB/默认') + '）';
  }],
  ['充电泵', (s) => {
    const v = num(s.cp_vin), m = num(s.cp_work_mode);
    if (v === null) return 'CP 节点未公开（待核实，不猜测）';
    return 'CP 输入 ' + (v / 1000).toFixed(2) + ' V · 模式 ' + (m === null ? '?' : m) + '；CP 输出节点未公开（待核实）';
  }],
  ['PPS 状态', (s) => {
    if (s.ppschg_ing === undefined) return 'UNKNOWN（ppschg_ing 节点不可读）';
    return 'ppschg_ing=' + s.ppschg_ing + (s.ppschg_power !== undefined ? ' · ppschg_power=' + s.ppschg_power : '');
  }],
  ['PPS 请求', (s) => {
    const d = ppsDiag(s);
    if (d.reqVol === null && d.itarget === null) return 'UNKNOWN（dmesg 无 PPS 请求记录）';
    return 'Vreq=' + (d.reqVol === null ? 'UNKNOWN' : d.reqVol + ' mV') +
           ' · Ireq=' + (d.itarget === null ? 'UNKNOWN' : d.itarget + ' mA') + '（dmesg 读取）';
  }],
  ['APDO / 选择', (s) => {
    const d = ppsDiag(s);
    if (!d.list.length) return 'UNKNOWN（未读到 APDO 能力日志）';
    const a = d.list.map((p) => '#' + p.i + ' ' + p.vmin + '–' + p.vmax + ' mV/' + p.imax + ' mA').join('；');
    return a + ' · 选择=' + (d.chosen ? '#' + d.chosen.i + '（按覆盖11V最大电流推断）' : 'UNKNOWN') +
           ' · adapter_max_curr=' + (d.adapter === null ? 'UNKNOWN' : d.adapter + ' mA') +
           ' · CPA功率=' + (d.ppsPower === null ? 'UNKNOWN' : d.ppsPower);
  }],
  ['充满预计', (s) => (num(s.time_to_full) > 0 ? Math.round(s.time_to_full / 60) + ' 分钟' : '--'), (s) => num(s.time_to_full) > 0],
];

/* 电池信息行也只用隐藏/显示切换，不每 tick 整表重建；只更新真正变了的文本 */
let infoBuilt = false;
function renderInfo(s) {
  const dl = $('#battinfo');
  if (!dl) return;
  if (!infoBuilt || dl.childElementCount !== INFO.length * 2) {
    dl.textContent = '';
    INFO.forEach(([k]) => {
      dl.appendChild(el('dt', null, k));
      dl.appendChild(el('dd', null, ''));
    });
    infoBuilt = true;
  }
  const nodes = dl.children;
  INFO.forEach(([k, f, when], i) => {
    const dt = nodes[i * 2], dd = nodes[i * 2 + 1];
    const show = !when || !!when(s);
    if (dt.hidden === show) dt.hidden = !show;
    if (dd.hidden === show) dd.hidden = !show;
    if (!show) return;
    const v = f(s);
    if (dd.textContent !== v) dd.textContent = v;
  });
}

const NS_SVG = 'http://www.w3.org/2000/svg';
function svgEl(t, a) {
  const n = document.createElementNS(NS_SVG, t);
  for (const k in a) n.setAttribute(k, a[k]);
  return n;
}

/* 刻度标尺：每 2% 一根短刻线，每 10% 一根长刻线，实线段表示当前电量。
   电量百分比没变时跳过重建（51 根线不必每 tick 重画一次）。 */
let scalePct = null;
function drawScale(pct) {
  const svg = $('#scale');
  if (!svg) return;
  if (scalePct === pct && svg.childElementCount) return;
  scalePct = pct;
  svg.textContent = '';
  const W = 600, H = 26, BASE = 20;
  svg.appendChild(svgEl('line', { class: 'base', x1: 0, y1: BASE, x2: W, y2: BASE }));
  for (let p = 0; p <= 100; p += 2) {
    const x = (W * p) / 100;
    const major = p % 10 === 0;
    svg.appendChild(svgEl('line', {
      class: 'tick' + (major ? ' major' : ''),
      x1: x, y1: BASE, x2: x, y2: BASE - (major ? 9 : 4)
    }));
  }
  const w = (W * Math.max(0, Math.min(100, pct))) / 100;
  if (w > 0) svg.appendChild(svgEl('line', { class: 'fill', x1: 0, y1: BASE, x2: w, y2: BASE }));
}

function setText(node, txt) {
  if (node && node.textContent !== txt) node.textContent = txt;
}

function renderRing(s) {
  const soc = num(s.soc);
  const pct = soc === null || soc < 0 ? 0 : Math.min(100, soc);
  setText($('#m-soc'), soc === null || soc < 0 ? '--' : String(soc));
  drawScale(pct);
  const i = absOr(s.current_ma);
  const st = String(s.status || '');
  setText($('#m-status'), STATUS_ZH[st] || (s.usb_online === 1 ? '充电中' : '放电中'));
  setText($('#m-sub'), i === null ? '--' : i + ' mA');
}

function pushSeries(s) {
  const v = num(s.vbat_mv), i = absOr(s.current_ma), t = num(s.temp_dc);
  const p = (v !== null && v > 0 && i !== null) ? (v * i * CELL_SERIES) / 1e6 : null;
  const inp = inputPower(s);
  const add = (k, x) => {
    if (x === null || !isFinite(x)) return;
    S.series[k].push(x);
    if (S.series[k].length > KEEP) S.series[k].shift();
  };
  if (inp) add('input', inp.w);
  add('power', p);
  add('current', i);
  if (v !== null && v > 0) add('voltage', v * CELL_SERIES);
  add('temp', (t === null || t <= -1000) ? null : t / 10);
}

const CHART_UNIT = { input: 'W', power: 'W', current: 'mA', voltage: 'mV', temp: '°C' };

function drawChart() {
  const svg = $('#chart');
  const data = S.series[S.chartKey];
  svg.textContent = '';
  /* 用实际像素宽高做 viewBox，避免窄屏把文字与图形横向压扁 */
  const box = svg.parentElement;
  const W = Math.max(260, Math.round((box && box.clientWidth) || 640));
  const H = Math.max(160, Math.round((box && box.clientHeight) || 220));
  svg.setAttribute('viewBox', '0 0 ' + W + ' ' + H);
  const PL = 46, PR = 8, PT = 12, PB = 24;

  const mk = svgEl;

  if (data.length < 2) {
    const tx = mk('text', { x: W / 2, y: H / 2, 'text-anchor': 'middle', class: 'lbl' });
    tx.textContent = '正在采集';
    svg.appendChild(tx);
    return;
  }

  let lo = Math.min.apply(null, data), hi = Math.max.apply(null, data);
  if (hi - lo < 1e-6) { hi = lo + 1; }
  const pad = (hi - lo) * 0.12;
  lo -= pad; hi += pad;

  const X = (i) => PL + (W - PL - PR) * (i / (data.length - 1));
  const Y = (v) => PT + (H - PT - PB) * (1 - (v - lo) / (hi - lo));

  for (let g = 0; g <= 3; g++) {
    const v = lo + (hi - lo) * (g / 3);
    const y = Y(v);
    svg.appendChild(mk('line', { class: 'axis', x1: PL, y1: y, x2: W - PR, y2: y }));
    const tx = mk('text', { class: 'lbl', x: PL - 6, y: y + 4, 'text-anchor': 'end' });
    tx.textContent = Math.abs(v) >= 100 ? v.toFixed(0) : v.toFixed(1);
    svg.appendChild(tx);
  }

  let d = '', a = '';
  data.forEach((v, i) => {
    const x = X(i).toFixed(1), y = Y(v).toFixed(1);
    d += (i ? 'L' : 'M') + x + ' ' + y + ' ';
  });
  a = d + 'L' + X(data.length - 1).toFixed(1) + ' ' + (H - PB) +
      ' L' + PL + ' ' + (H - PB) + ' Z';
  svg.appendChild(mk('path', { class: 'area', d: a }));
  svg.appendChild(mk('path', { class: 'line', d: d }));
  svg.appendChild(mk('circle', {
    class: 'dot', cx: X(data.length - 1), cy: Y(data[data.length - 1]), r: 3.2 }));

  const u = mk('text', { class: 'lbl', x: W - PR, y: H - 6, 'text-anchor': 'end' });
  u.textContent = CHART_UNIT[S.chartKey] + ' - 最近 ' + data.length + ' 点';
  svg.appendChild(u);
}

/* ------------------------------------------------------------ 引擎门禁 -- */

/* 后端 bin/engine-status.sh 的契约：每行 KEY=VALUE。只认这些键，其余输出忽略；
   读取失败、输出为空或拿不到合法的 ENGINE 时一律按不可写处理。 */
const ENGINE_KEYS = [
  'ENGINE', 'ENGINE_REASON', 'BL_STATE', 'VB_STATE', 'FLASH_LOCKED',
  'JAILBREAK', 'CVCHG_STATE', 'KERNEL_ENGINE', 'DTBO_WRITE_ALLOWED',
  'PROPS_SPOOFED', 'BL_SOURCE', 'ENGINE_POLICY',
];
const ENGINE_REASON_ZH = {
  'engine-missing': '纯引擎模式（未检测到 cvchg）',
  'bl-unlocked': 'BL 已解锁',
  'jailbreak': '越狱/临时 root',
  'bl-locked': 'BL 锁定/假回锁',
  'bl-unknown': 'BL 状态未知',
  'cvchg-present': '检测到 cvchg 内核引擎',
};
const BL_ZH = { unlocked: '已解锁', locked: '已锁定', unknown: '未知' };
const VB_ZH = { green: '绿色', orange: '橙色', yellow: '黄色', red: '红色', unknown: '未知' };
const CVCHG_ZH = { running: '运行中', installed: '已安装', missing: '未安装' };
/* BL 判定来源（env.sh 的 BL_SOURCE）：cmdline 权威、props 属性回退、none 无信息 */
const BL_SOURCE_ZH = { cmdline: 'cmdline', props: 'props', none: '无' };
/* 门禁生效时一并挡住的写入口（横幅/提示文案共用） */
const ENGINE_LOCKED_ACTIONS = '「应用并重启」、「还原为原厂」、功能开关（DTBO/运行时）、运行时解限写入与恒压参数保存';

let engineReq = null;

function parseEngineStatus(r) {
  if (!r || r.code !== 0) return null;
  const text = String(r.stdout || '');
  const out = {};
  const take = (k, v) => {
    if (ENGINE_KEYS.indexOf(k) < 0) return;
    if (v === undefined || v === null) return;
    const s = String(v).trim();
    if (!s) return;
    out[k] = s.slice(0, 64);
  };
  text.split(/\r?\n/).forEach((line) => {
    const s = line.trim();
    if (!s || s.charAt(0) === '#') return;
    const i = s.indexOf('=');
    if (i <= 0) return;
    take(s.slice(0, i).trim(), s.slice(i + 1));
  });
  /* 容错：若后端改为单层 JSON 输出，也能读出同一组键；KEY=VALUE 仍是首选契约 */
  if (out.ENGINE === undefined) {
    const t = text.trim();
    if (t.charAt(0) === '{') {
      try {
        const j = JSON.parse(t);
        if (j && typeof j === 'object' && !Array.isArray(j)) {
          Object.keys(j).forEach((k) => take(k, j[k]));
        }
      } catch (e) { /* 不是合法 JSON，按读取失败处理 */ }
    }
  }
  if (out.ENGINE !== 'dtbo' && out.ENGINE !== 'kernel') return null;
  out.ok = true;
  return out;
}

function engineAllowsWrite() {
  const e = S.engine;
  if (!e || !e.ok) return false;
  if (e.ENGINE === 'dtbo' && e.DTBO_WRITE_ALLOWED === '1') return true;
  /* coexist（默认）：分区静态规则由开机服务写入，也允许在界面改静态项后应用（写 dtbo，重启生效）；
     动态控制仍由内置引擎负责，unthrottle 不启动。 */
  return e.ENGINE === 'kernel' && e.ENGINE_POLICY === 'coexist' &&
    e.BL_STATE === 'unlocked' && String(e.JAILBREAK) === '0';
}

/* 还原只“写回原厂 dtbo”，不改变控制权：内核优先 + BL 可写 + 非越狱时允许，
   便于从分区优先切到内核优先后清掉本模块的静态规则（需重启才让内核看到原厂 DT）。 */
function engineAllowsRevert() {
  const e = S.engine;
  if (!e || !e.ok) return false;
  if (engineAllowsWrite()) return true;
  return e.ENGINE === 'kernel' && (e.ENGINE_POLICY === 'kernel' || e.ENGINE_POLICY === 'coexist') &&
    e.BL_STATE === 'unlocked' && String(e.JAILBREAK) === '0';
}

function engineCvchgMissing() {
  const e = S.engine;
  if (!e || !e.ok) return false;
  return e.CVCHG_STATE === 'missing' || e.KERNEL_ENGINE === 'missing';
}

function engineReasonText(e) {
  const r = String((e && e.ENGINE_REASON) || '');
  if (!r) return '未给出原因';
  return ENGINE_REASON_ZH[r] || r;
}

function cvchgText(e) {
  if (e && CVCHG_ZH[e.CVCHG_STATE]) return CVCHG_ZH[e.CVCHG_STATE];
  if (e && e.KERNEL_ENGINE === 'missing') return '未安装';
  if (e && e.KERNEL_ENGINE === 'cvchg') return '已安装';
  return '状态未知';
}

function engineEnvText(e) {
  const parts = [];
  if (e && e.BL_STATE) parts.push('BL ' + (BL_ZH[e.BL_STATE] || e.BL_STATE));
  if (e && e.VB_STATE) parts.push('VB ' + (VB_ZH[e.VB_STATE] || e.VB_STATE));
  if (e && e.FLASH_LOCKED === '1') parts.push('flash 已锁');
  if (e && e.JAILBREAK === '1') parts.push('已越狱');
  /* 12 键契约新增项：旧后端没有这两键时不显示，不报错 */
  if (e && e.BL_SOURCE) parts.push('判定来源 ' + (BL_SOURCE_ZH[e.BL_SOURCE] || e.BL_SOURCE));
  if (e && e.PROPS_SPOOFED === '1') parts.push('属性被 resetprop 伪装（以 cmdline 为准）');
  return parts.join(' · ');
}

/* 引擎状态行上的精简版（横幅在可写时是隐藏的，这里要能一直看到） */
function engineBriefEnv(e) {
  const parts = [];
  if (e && e.BL_SOURCE) parts.push('判定来源 ' + (BL_SOURCE_ZH[e.BL_SOURCE] || e.BL_SOURCE));
  if (e && e.PROPS_SPOOFED === '1') parts.push('属性被 resetprop 伪装');
  return parts.join(' · ');
}

function engineStatusText() {
  const e = S.engine;
  if (!e) return '引擎状态检测中…';
  if (!e.ok) return '引擎状态读取失败 · 已禁用写入';
  const brief = engineBriefEnv(e);
  const tail = brief ? ' · ' + brief : '';
  if (e.ENGINE === 'kernel') {
    if (engineCvchgMissing()) return '内核引擎 · 未检测到 cvchg · 已禁用写入' + tail;
    if (e.ENGINE_POLICY === 'coexist' && e.BL_STATE === 'unlocked' && String(e.JAILBREAK) === '0') {
      return '共存模式（分区优先） · cvchg ' + cvchgText(e) + ' · 分区静态规则 + 引擎动态' + tail;
    }
    return '内核引擎 · cvchg ' + cvchgText(e) + ' · ChargeKit 不写 dtbo' + tail;
  }
  const cvNote = (e.CVCHG_STATE && e.CVCHG_STATE !== 'missing')
    ? ' · cvchg ' + cvchgText(e) + '（策略=' + (e.ENGINE_POLICY || 'coexist') + '）'
    : '';
  return 'DTBO 引擎 · ' + (engineAllowsWrite() ? '可写' : '不可写') + cvNote + tail;
}

function engineShortBlock() {
  const e = S.engine;
  if (!e) return '正在检测引擎状态';
  if (!e.ok) return '引擎状态读取失败';
  if (e.ENGINE === 'kernel') return e.ENGINE_POLICY === 'coexist' ? 'coexist：分区静态规则由开机服务写入，引擎动态控制' : '内核引擎模式，不写 dtbo';
  return '当前不允许写入 dtbo';
}

function engineGateMsg() {
  const e = S.engine;
  if (!e) return '正在检测引擎状态，暂时禁用写入。';
  if (!e.ok) return '引擎状态读取失败：已禁用' + ENGINE_LOCKED_ACTIONS + '，请重新检测。';
  if (engineAllowsWrite()) return '';
  if (e.ENGINE === 'kernel') {
    if (engineCvchgMissing()) {
      return '内核引擎接管：未检测到 cvchg，ChargeKit 不会写 dtbo，请先安装 cvchg（内核引擎）；dtbo 还原、功能开关（DTBO/运行时）、运行时解限与恒压保存同样已禁用。';
    }
    return '内核引擎接管：充电控制由 cvchg 接管，ChargeKit 不写 dtbo/不启动 unthrottle；dtbo 还原、功能开关（DTBO/运行时）、运行时解限与恒压保存同样已禁用。';
  }
  if (e.DTBO_WRITE_ALLOWED !== '1') return '当前不允许写入 dtbo：已禁用' + ENGINE_LOCKED_ACTIONS + '。';
  return '';
}

function engineRefusalText(kind) {
  const e = S.engine;
  const revert = kind === 'revert';
  const tail = revert
    ? '内核引擎模式下不写 dtbo（包括还原）；如需还原，请按文档/快速启动方式处理。'
    : '内核引擎模式下不写 dtbo（包括「应用并重启」与「还原为原厂」）。';
  if (!e || !e.ok) {
    return '引擎状态读取失败，无法确认当前引擎；已拒绝写入，请先重新检测。' +
      (revert ? '本次未执行还原。' : '');
  }
  if (e.ENGINE === 'kernel') {
    const coex = e.ENGINE_POLICY === 'coexist' && !revert;
    return (engineCvchgMissing()
      ? '当前为内核引擎，且未检测到 cvchg。ChargeKit 不会写 dtbo，请先安装 cvchg（内核引擎）。'
      : (coex ? '当前为 coexist：分区静态规则负责核心参数（开机服务自动写全量规则），引擎负责动态协议；写入请用 coexist-apply.sh apply。'
              : '当前为内核引擎，充电控制由 cvchg 接管；ChargeKit 不写 dtbo、不启动 unthrottle。')) + tail;
  }
  return '当前不允许写入 dtbo（DTBO_WRITE_ALLOWED=' +
    (e.DTBO_WRITE_ALLOWED === undefined ? '未提供' : e.DTBO_WRITE_ALLOWED) + '）。' +
    (revert ? '本次未执行还原。' : '');
}

function showEngineBanner(cls, head, lines) {
  const b = $('#engine-banner');
  if (!b) return;
  b.className = 'banner engine-banner ' + cls;
  b.textContent = '';
  b.appendChild(el('div', 'eng-head', head));
  lines.forEach((line) => {
    if (line) b.appendChild(el('div', 'eng-line', line));
  });
  b.hidden = false;
}

function renderEngine() {
  const line = $('#engine-line');
  const text = $('#engine-text');
  const b = $('#engine-banner');
  if (!line || !text || !b) return;
  const e = S.engine;
  line.classList.toggle('is-ok', engineAllowsWrite());
  line.classList.toggle('is-blocked', !!(e && e.ok && e.ENGINE === 'dtbo' && !engineAllowsWrite()));
  line.classList.toggle('is-kernel', !!(e && e.ok && e.ENGINE === 'kernel'));
  line.classList.toggle('is-fail', !!(e && !e.ok));
  text.textContent = engineStatusText();

  if (!e) { b.hidden = true; return; }
  if (!e.ok) {
    showEngineBanner('bad', '引擎状态读取失败', [
      '无法确认当前由 DTBO 还是内核引擎接管；已禁用' + ENGINE_LOCKED_ACTIONS + '，不把命令失败当成可写。',
      '请点「重新检测」或刷新页面重试。',
    ]);
    return;
  }
  if (e.ENGINE === 'kernel') {
    const missing = engineCvchgMissing();
    const env = engineEnvText(e);
    const coex = !missing && e.ENGINE_POLICY === 'coexist' &&
      e.BL_STATE === 'unlocked' && String(e.JAILBREAK) === '0';
    if (coex) {
      showEngineBanner('ok', '共存模式（分区优先 + 引擎动态）', [
        '分区静态规则：按配置由开机服务写入（PD/QC 27W、UFCS/PPS 等）；动态控制：内置 GPL 引擎（曲线/温控/旁路/诊断）。',
        '功能页、应用/还原可用；改静态项后写 dtbo，重启让内核读取新 DT。unthrottle 不启动。',
        env ? '环境：' + env : '',
      ]);
      return;
    }
    const cur = e.KERNEL_ENGINE === 'cvchg' ? '当前使用内核引擎（cvchg）' : '当前使用内核引擎';
    showEngineBanner(missing ? 'bad' : 'warn', '内核引擎接管中', [
      '原因：' + engineReasonText(e) + '。' + cur + '；cvchg 状态：' + cvchgText(e) + '。',
      missing ? '未检测到 cvchg，ChargeKit 不会写 dtbo，请先安装 cvchg（内核引擎）。'
              : '充电控制由 cvchg 接管，ChargeKit 不写 dtbo/不启动 unthrottle。',
      '已禁用' + ENGINE_LOCKED_ACTIONS + '。' + (env ? '（' + env + '）' : ''),
    ]);
    return;
  }
  if (e.DTBO_WRITE_ALLOWED !== '1') {
    const env = engineEnvText(e);
    showEngineBanner('bad', 'DTBO 引擎 · 当前不允许写入 dtbo', [
      'DTBO_WRITE_ALLOWED=' + (e.DTBO_WRITE_ALLOWED === undefined ? '未提供' : e.DTBO_WRITE_ALLOWED) +
      '（原因：' + engineReasonText(e) + '）。',
      '已禁用' + ENGINE_LOCKED_ACTIONS + '。BL 锁定或回锁时请先解锁，或改用内核引擎。',
      env ? '环境：' + env : '',
    ]);
    return;
  }
  b.hidden = true;
}

/* 门禁视觉：灰掉开关、行标「门禁禁用」、功能页顶部常显原因。
   只靠 opacity 的绿色开关很容易被看成“可点”，所以再加文字和整行样式。 */
function syncGateTag(sw, gated) {
  const row = sw && sw.parentElement;
  if (!row || !row.classList) return;
  row.classList.toggle('is-gated', !!gated);
  let tag = null;
  for (let i = 0; i < row.children.length; i++) {
    if (row.children[i].classList && row.children[i].classList.contains('gate-tag')) { tag = row.children[i]; break; }
  }
  if (gated) {
    if (!tag) {
      tag = el('span', 'gate-tag', '门禁禁用');
      row.insertBefore(tag, sw);
    }
    if (sw) sw.title = '引擎门禁：' + engineShortBlock() + '（点不动是门禁生效）';
  } else {
    if (tag && tag.parentNode) tag.parentNode.removeChild(tag);
    if (sw) sw.removeAttribute('title');
  }
}

function syncFeaturesGateNote() {
  const n = $('#features-gate');
  if (!n) return;
  if (engineAllowsWrite() || !S.engine) { n.hidden = true; n.textContent = ''; return; }
  const e = S.engine;
  let why;
  if (!e.ok) why = '引擎状态读取失败';
  else if (e.ENGINE === 'kernel') why = '内核引擎接管' + (engineCvchgMissing() ? '（cvchg 未安装）' : '（cvchg 已接管）');
  else why = '当前不允许写 dtbo（' + engineReasonText(e) + '）';
  n.textContent = '引擎门禁：' + why + '。本页开关、应用、温度与恒压保存已禁用；点不动是门禁生效，不是页面卡死。完整原因见顶部引擎状态，可点「重新检测」。';
  n.hidden = false;
}

function syncUtGateNote() {
  const box = $('#ut-list');
  if (!box) return;
  let note = box.querySelector('.engine-gate-note');
  const msg = engineGateMsg();
  if (!msg) { if (note) note.remove(); return; }
  if (!note) {
    note = el('div', 'row-warn engine-gate-note');
    box.insertBefore(note, box.firstChild);
  }
  note.textContent = msg;
}

function applyEngineGate() {
  const allow = engineAllowsWrite();
  const revert = $('#revert');
  if (revert) revert.disabled = !engineAllowsRevert();
  const cvSave = $('#cv-save');
  if (cvSave) cvSave.disabled = !allow;
  $$('#dtbo-list .sw').concat($$('#rt-list .sw')).forEach((sw) => {
    sw.disabled = !allow || sw.dataset.locked === '1';
    syncGateTag(sw, !allow);
    if (!allow) sw.title = '引擎门禁：' + engineShortBlock() + '（点不动是门禁生效）';
  });
  const utSave = $('#ut-save');
  if (utSave) utSave.disabled = !allow;
  ['#ut-batt', '#ut-usb'].forEach((sel) => {
    const inp = $(sel);
    if (inp) inp.disabled = !allow;
  });
  $$('#ut-list .sw').forEach((sw) => {
    sw.disabled = !allow || sw.dataset.busy === '1';
    syncGateTag(sw, !allow);
  });
  syncUtGateNote();
  syncFeaturesGateNote();
  syncCvGate();       /* 恒压配置/默认值没读成功时保持禁用；不覆盖引擎门禁结果 */
  if (S.sectionsLoaded) updateApplyBar();
  else if (!allow) {
    const ap = $('#apply');
    if (ap) ap.disabled = true;
  }
}

async function loadEngine(force) {
  if (engineReq) return engineReq;
  if (!force && S.engine && S.engineAt && Date.now() - S.engineAt < ENGINE_TTL) {
    renderEngine();
    applyEngineGate();
    return S.engine;
  }
  engineReq = (async () => {
    let r;
    try {
      r = await shell('sh ' + MOD + '/bin/engine-status.sh');
    } catch (e) {
      r = { code: -1, stdout: '', stderr: String(e) };
    }
    let parsed = null;
    try { parsed = parseEngineStatus(r); } catch (e) { parsed = null; }
    S.engineAt = Date.now();
    S.engine = parsed || { ok: false, code: r ? r.code : -1 };
    try { renderEngine(); } catch (e) { /* 界面更新失败不影响已记录的保守状态 */ }
    try { applyEngineGate(); } catch (e) { /* 同上 */ }
    return S.engine;
  })();
  try { return await engineReq; } finally { engineReq = null; }
}

/* 写入入口统一再校验：被门禁挡住时已提示并刷新门禁，返回 true */
async function engineDenyWrite(label) {
  await loadEngine(true);
  if (engineAllowsWrite()) return false;
  applyEngineGate();
  toast((label || '写入') + '已禁用：' + engineShortBlock());
  return true;
}

async function refuseEngineAction(title, kind) {
  updateApplyBar();
  applyEngineGate();
  renderEngine();
  await noticeBox(title || '无法写入 dtbo', engineRefusalText(kind));
}

/* ------------------------------------------------------------ 功能 ---- */

/* 想要的状态：拨动过的以界面为准，否则取配置 */
const want = (sec) => (S.pending[sec.id] !== undefined ? S.pending[sec.id] : sec.enabled);
const isDtbo = (sec) => !sec.runtime && sec.supported;

/* 必需项随其他功能一起写入。还原成原厂之后，要等用户重新启用了某项功能才会再带上 */
function wantForced() {
  return !S.dtbo.reverted || S.sections.some((x) => isDtbo(x) && !x.force && want(x));
}
/* 是否需要写分区，以分区里的实际内容为准，而不是看配置有没有改过。
   这样「默认开着但还没写」「系统更新后被还原」「上次写入失败」都能重新应用 */
function needWrite(sec) {
  if (!isDtbo(sec)) return false;
  return (sec.force ? wantForced() : want(sec)) !== sec.active;
}

const FEATURE_DESC = {
  rm_lcf: '移除 LCF 充电结束策略（可选）：内核不再自行判满，把充满的最后一程交给恒压涓流守护',
  ddrc: '解除深放降容：深放计数不再累积，放电截止电压固定在地板值，不再按截止电压修正 FCC',
  proto_pps: '允许 PPS 协议握手；关闭后不主动协商 PPS',
  proto_ufcs: '允许 UFCS 协议握手；关闭后不主动协商 UFCS',
  proto_svooc: '允许 SVOOC 协议握手；关闭后不主动协商 SVOOC',
  fake_temp: '电池温度伪装：向温度上报节点写入固定值并锁死权限；温度墙高温档需要它配合',
  lock_votes: '解除系统充电限流（非开屏开关）：锁定系统下发的充电限流；开屏解限请用 unthrottle 的 SCREEN_RELAX，建议保持关闭',
  cv_daemon: '恒压涓流守护：UFCS 与 PPS 快充到末段时按恒压目标逐步收流，判满后结束快充',
  pdqc_27w: 'PD/QC 27W（3A）：仅放宽 PD/QC 输入上限；UFCS/PPS/VOOC、FCC 和温控保持原厂',
  ufcs120_pps65: 'UFCS 120W/10.95A 与 PPS 10.95A：实际受 APDO/CP/CPA/温控限制；不改满电电压和温控',
  batt_therm: '温度墙抬高到 48/53 摄氏度：需配合温度伪装才会走到 53 度档',
  soc_smooth: '显示真实电量（soc 平滑/实际电量）',
};
const DEFAULT_ON = new Set(['pdqc_27w', 'ufcs120_pps65', 'soc_smooth', 'proto_pps', 'proto_ufcs', 'proto_svooc']);
const FEATURE_CONFIRM = {
  fake_temp: ['开启电池温度伪装', '会向温度上报节点写入固定温度并锁死权限，属于高风险操作；温度墙高温档依赖它。确认开启？'],
  lock_votes: ['开启解除系统充电限流', '会锁定系统下发的充电限流，可能绕过系统主动限流；开屏解限请用 SCREEN_RELAX，建议保持关闭。确认开启？'],
  batt_therm: ['开启温度墙抬高', '会把温度墙提高到 48/53°C，显著增加发热与电池风险，并需温度伪装配合。确认开启？'],
  ddrc: ['开启解除深放降容', '电池会被允许放到更低电压，长期可能加速容量衰减。确认开启？'],
  rm_lcf: ['开启移除 LCF', '充满的最后一程将交给恒压守护；若未启用恒压守护，充满后可能仍有小电流。确认开启？'],
  cv_daemon: ['开启恒压涓流守护', '该功能直接控制充电电流，参数需按实际设备核实后再调整。确认开启？'],
};

function sectionRow(sec) {
  const row = el('div', 'row');
  const main = el('div', 'row-main');
  const title = el('div', 'row-title');
  title.appendChild(el('strong', null, sec.title || sec.id));
  if (!DEFAULT_ON.has(sec.id) && !sec.force) title.appendChild(el('span', 'pill', '默认关'));
  if (sec.force)   title.appendChild(el('span', 'pill lock', '模块必需'));
  if (sec.active)  title.appendChild(el('span', 'pill live', '已写入'));
  if (!sec.runtime && !sec.supported) title.appendChild(el('span', 'pill lock', '本机不适用'));
  if (needWrite(sec)) title.appendChild(el('span', 'pill chg', '待写入'));
  main.appendChild(title);

  const desc = sec.desc || FEATURE_DESC[sec.id];
  if (desc) main.appendChild(el('div', 'row-desc', desc));
  if (sec.warn) main.appendChild(el('div', 'row-warn', sec.warn));
  if (sec.suggest) {
    const s = sec.suggest.trim();
    const dep = S.sections.find((x) => x.id === s);
    if (dep && !want(dep) && !dep.active)
      main.appendChild(el('div', 'row-warn',
        '建议同时启用: ' + (dep.title || s)));
  }
  row.appendChild(main);

  const sw = el('button', 'sw');
  const busy = S.busy[sec.id] !== undefined;
  const cur = busy ? S.busy[sec.id] : sec.force ? wantForced() : want(sec);
  sw.setAttribute('role', 'switch');
  sw.setAttribute('aria-checked', String(!!cur));
  sw.setAttribute('aria-label', sec.title || sec.id);
  /* 记录按钮自身原本就不可用的原因（busy/必需项/本机不适用），
     门禁恢复时不能把这类按钮误放开 */
  const locked = !!(busy || sec.force || (!sec.runtime && !sec.supported));
  if (locked) sw.dataset.locked = '1';
  sw.disabled = locked || !engineAllowsWrite();
  sw.onclick = () => onToggle(sec, sw);
  row.appendChild(sw);
  return row;
}

/* 取命令输出里最有用的一行作为提示 */
function errLine(r, dflt) {
  const m = (r.stderr + '\n' + r.stdout).split('\n').map((x) => x.trim())
    .filter((x) => x.indexOf('error:') === 0);
  return m.length ? m[0].slice(6).trim() : dflt;
}

/* 各运行时开关对应的命令 */
function runtimeCmd(id, on) {
  if (id.indexOf('proto_') === 0) return 'batt proto ' + id.slice(6) + (on ? ' on' : ' off');
  if (id === 'fake_temp')  return 'batt faketemp ' + (on ? 'on' : 'off');
  if (id === 'lock_votes') return 'batt lockvotes ' + (on ? 'on' : 'off');
  if (id === 'cv_daemon')  return 'daemon ' + (on ? 'start' : 'stop');
  return '';
}

/* unthrottle 的开关不在 obk 的 profile 里，走独立的受限配置脚本 */
const UT_KEYS = [
  ['ENABLE', '启用运行时解限', '总开关；关闭后不剥离任何策略票并撤销本模块的强制'],
  ['SCREEN_RELAX', '解除开屏限流', '默认关闭：保留原厂开屏限流；开启=去掉亮屏/系统策略票（不再剥离 COOL_DOWN）'],
  ['THERMAL_RELAX', '温控解限', '默认关闭：原厂温控，兜底按 48/53°C；开启=按温度上限（默认 45/50，最高 48/53）并剥离温控票'],
  ['STOP_HORAE', '温控解限时停止 horae 服务', '默认关闭；只在“温控解限”开启时生效；恢复时验证并重试'],
];

const UT_CONFIRM = {
  SCREEN_RELAX: ['开启解除开屏限流', '会去掉亮屏/系统策略限流票（不再剥离 COOL_DOWN），可能提高亮屏充电功率与发热。确认开启？'],
  THERMAL_RELAX: ['开启温控解限', '会剥离温控票并按设置的电池/尾插温度上限运行（最高 48/53°C），明显增加发热与电池负荷。确认开启？'],
  STOP_HORAE: ['开启停止 horae', '会在充电时停止 horae 温控/功耗服务，可能影响亮屏温控与降档。确认开启？'],
};

function renderUnthrottle() {
  const box = $('#ut-list');
  if (!box) return;
  box.textContent = '';
  const allow = engineAllowsWrite();
  if (S.ut.ENABLE !== '1') {
    box.appendChild(el('div', 'row-warn', '总开关已关闭：下面的开屏/温控/horae 开关暂时不生效。'));
  }
  UT_KEYS.forEach(([key, title, desc]) => {
    const row = el('div', 'row');
    const main = el('div', 'row-main');
    const t = el('div', 'row-title');
    t.appendChild(el('strong', null, title));
    main.appendChild(t);
    main.appendChild(el('div', 'row-desc', desc));
    row.appendChild(main);
    const sw = el('button', 'sw');
    sw.setAttribute('role', 'switch');
    sw.setAttribute('aria-checked', String(S.ut[key] === '1'));
    sw.setAttribute('aria-label', title);
    sw.disabled = !allow;
    sw.onclick = () => onToggleUnthrottle(key, sw);
    row.appendChild(sw);
    box.appendChild(row);
  });
  const b = $('#ut-batt'), u = $('#ut-usb');
  if (b) { b.value = S.ut.BATT_TEMP_LIMIT || '45'; b.disabled = !allow; }
  if (u) { u.value = S.ut.USB_TEMP_LIMIT || '50'; u.disabled = !allow; }
  const save = $('#ut-save');
  if (save) save.disabled = !allow;
  applyEngineGate();
}

async function loadUnthrottle() {
  let r;
  try { r = await shell('sh ' + MOD + '/unthrottle/ui-config.sh get'); }
  catch (e) { r = { code: -1, stdout: '', stderr: String(e) }; }
  if (r.code === 0) {
    r.stdout.split('\n').forEach((line) => {
      const i = line.indexOf('=');
      if (i > 0) S.ut[line.slice(0, i)] = line.slice(i + 1).trim();
    });
  }
  S.utLoaded = r.code === 0;
  renderUnthrottle();
  return r;
}

/* 功能页首次进入时读；读取失败下次进页会重试 */
function ensureUnthrottle() {
  if (S.utLoaded) return Promise.resolve(null);
  if (S.utReq) return S.utReq;
  S.utReq = loadUnthrottle().catch(() => null).finally(() => { S.utReq = null; });
  return S.utReq;
}

async function onToggleUnthrottle(key, sw) {
  if (!UT_KEYS.some((x) => x[0] === key)) return;
  if (await engineDenyWrite('运行时解限')) return;
  const next = sw.getAttribute('aria-checked') !== 'true';
  let confirmed = false;
  if (next && UT_CONFIRM[key]) {
    const [t, b] = UT_CONFIRM[key];
    const ok = await confirmBox(t, b);
    if (!ok) return;
    confirmed = true;
  }
  /* 确认框停留期间 BL / cvchg 可能已变化 */
  if (confirmed && await engineDenyWrite('运行时解限')) return;
  sw.disabled = true;
  sw.dataset.busy = '1';
  const r = await exclusive(() =>
    shell('sh ' + MOD + '/unthrottle/ui-config.sh set ' + key + ' ' + (next ? 1 : 0)));
  if (r.code === 0) {
    S.ut[key] = next ? '1' : '0';
    toast((UT_KEYS.find((x) => x[0] === key) || [key])[1] + ' 已' + (next ? '开启' : '关闭'));
  } else {
    toast('保存失败：' + errLine(r, '无法写入运行时解限配置'));
  }
  await loadUnthrottle();
}

async function saveUtTemp() {
  if (await engineDenyWrite('运行时解限')) return;
  const b = ($('#ut-batt').value || '').trim();
  const u = ($('#ut-usb').value || '').trim();
  if (!okNum(b) || !okNum(u)) { toast('温度上限必须是整数'); return; }
  if (+b < 35 || +b > 48) { toast('电池温度上限需在 35–48°C'); return; }
  if (+u < 35 || +u > 53) { toast('尾插温度上限需在 35–53°C'); return; }
  /* 两个温度在同一次命令里校验并原子替换配置，避免只保存一半 */
  const r = await exclusive(() =>
    shell('sh ' + MOD + '/unthrottle/ui-config.sh set BATT_TEMP_LIMIT ' + String(+b) + ' USB_TEMP_LIMIT ' + String(+u)));
  if (r.code === 0 &&
      r.stdout.indexOf('BATT_TEMP_LIMIT=' + String(+b)) >= 0 &&
      r.stdout.indexOf('USB_TEMP_LIMIT=' + String(+u)) >= 0) {
    toast('温度上限已保存（原子写入）' + (S.ut.THERMAL_RELAX !== '1' ? '；温控解限关闭时仍按 48/53°C 兜底' : ''));
  } else {
    toast('保存失败：' + errLine(r, '无法写入温度上限'));
  }
  await loadUnthrottle();
}

async function onToggle(sec, sw) {
  /* 任何切换入口先重读引擎；内核/不可写/读取失败时连 pending 都不改 */
  if (await engineDenyWrite('功能切换')) return;
  const cur = sw.getAttribute('aria-checked') === 'true';
  const next = !cur;
  if (!okId(sec.id)) { toast('功能标识非法，已忽略'); return; }
  let confirmed = false;
  if (next && FEATURE_CONFIRM[sec.id]) {
    const [t, b] = FEATURE_CONFIRM[sec.id];
    const ok = await confirmBox(t, b);
    if (!ok) return;
    confirmed = true;
  }
  /* 确认框停留期间 BL / cvchg 可能已变化 */
  if (confirmed && await engineDenyWrite('功能切换')) return;

  if (!sec.runtime) {
    S.pending[sec.id] = next;
    renderSections();
    updateApplyBar();
    return;
  }

  S.gen++;                       /* 还在路上的读取结果已经过期 */
  S.busy[sec.id] = next;
  renderSections();
  exclusive(async () => {
    /* 排队期间状态也可能变化，真正改配置/节点前再校验一次 */
    if (await engineDenyWrite('功能切换')) {
      delete S.busy[sec.id];
      renderSections();
      updateApplyBar();
      return;
    }
    await obk('cfg set ' + sec.id + '=' + (next ? '1' : '0'));
    const c = runtimeCmd(sec.id, next);
    const r = c ? await obk(c) : { code: 0, stdout: '', stderr: '' };
    if (r.code !== 0) {
      toast('设置失败: ' + errLine(r, '节点不可用'));
      await obk('cfg set ' + sec.id + '=' + (cur ? '1' : '0'));
    } else {
      toast((sec.title || sec.id) + (next ? ' 已开启' : ' 已关闭') +
        (next && sec.id.indexOf('proto_') === 0 ? '，重插充电器后生效' : ''));
    }
    delete S.busy[sec.id];
    await loadSections();
  });
}

function updateApplyBar() {
  const n = S.sections.filter(needWrite).length;
  const allow = engineAllowsWrite();
  $('#apply').disabled = n === 0 || !allow;
  if (!allow) $('#dirty-hint').textContent = '引擎门禁 · ' + engineShortBlock() + ' · 已禁用写入';
  else if (n === 0) $('#dirty-hint').textContent = '分区内容与设定一致';
  else $('#dirty-hint').textContent = '有 ' + n + ' 项待写入分区';
}

function renderSections() {
  const d = $('#dtbo-list'), r = $('#rt-list');
  d.textContent = ''; r.textContent = '';
  S.sections.forEach((s) => {
    (s.runtime ? r : d).appendChild(sectionRow(s));
  });
  applyEngineGate();
}

async function loadSections() {
  const gen = ++S.gen;
  const j = await obkJson('prof list');
  if (!j || gen !== S.gen) return;      /* 期间又有新的改动或读取，以后来的为准 */
  S.sections = j.sections || [];
  S.dtbo = j;
  S.sectionsLoaded = true;
  $('#subtitle').textContent = j.device
    ? j.device + ' - ' + S.sections.length + ' 项功能'
    : '未识别机型';
  Object.keys(S.pending).forEach((k) => {
    const s = S.sections.find((x) => x.id === k);
    if (s && s.enabled === S.pending[k] && s.active === S.pending[k]) delete S.pending[k];
  });
  renderSections();
  updateApplyBar();
  dtboBanner();
  if (S.status) banner();     /* 功能数据晚到时，降容提示/横幅别等到下一次 tick 才更新 */
}

/* 功能页数据（标题、功能开关、运行时解限）不再在启动时全量读：
   首屏后后台补一次，或首次进功能页时读；读取失败下次进入/刷新会重试 */
function ensureSections() {
  if (S.sectionsLoaded) return Promise.resolve(null);
  if (S.sectionsReq) return S.sectionsReq;
  S.sectionsReq = loadSections().catch(() => null).finally(() => { S.sectionsReq = null; });
  return S.sectionsReq;
}

/* 分区内容与设定不一致的原因，在功能页顶部说清楚 */
function dtboBanner() {
  const b = $('#dtbo-banner');
  const n = S.sections.filter(needWrite).length;
  let t = '';
  if (S.dtbo.readable === false) t = '读不到 dtbo 分区，无法判断功能是否已写入。';
  else if (n && S.dtbo.stock && S.dtbo.baseline === 'none')
    t = '系统更新后 dtbo 已变回官方内容。点「应用并重启」即可重新写入，不需要重刷模块。';
  else if (n && S.dtbo.stock) t = 'dtbo 目前是官方内容，下面的功能还没有写入。';
  else if (S.dtbo.baseline === 'dirty')
    t = '安装时分区已被改动过，还原只能回到安装前的状态，不等于出厂。';
  b.hidden = !t;
  b.textContent = t;
}

async function doApply() {
  const todo = S.sections.filter(needWrite);
  if (!todo.length) return;
  /* 状态可能已过期（BL / cvchg 变化），写入前强制重读，不允许绕过按钮禁用 */
  await loadEngine(true);
  if (!engineAllowsWrite()) {
    await refuseEngineAction('无法写入 dtbo', 'apply');
    return;
  }
  const ok = await confirmBox('应用并重启',
    '将把 ' + todo.length + ' 项改动写入 dtbo 分区，随后需要重启才会生效。' +
    '写入过程中请勿关机。');
  if (!ok) return;

  await exclusive(() => writeSections());
}

async function writeSections() {
  /* 确认框期间状态可能变化，真正写分区前再校验一次 */
  if (await engineDenyWrite('dtbo 写入')) { updateApplyBar(); return; }
  $('#apply').disabled = true;
  $('#dirty-hint').textContent = '正在写入';
  const opt = S.sections.filter((x) => isDtbo(x) && !x.force);
  if (!opt.every((x) => okId(x.id))) { toast('存在非法功能标识，已中止'); updateApplyBar(); return; }
  /* 每一项都写成明确的值，之后默认值再变也不会影响用户的选择 */
  await obk('cfg set ' + opt.map((x) => x.id + '=' + (want(x) ? 1 : 0)).join(' '));
  const before = (await shell('cat /data/obk/restore.conf 2>/dev/null')).stdout;
  const r = await obk('prof apply');
  if (r.code !== 0) {
    appendLog(r.stdout + r.stderr);
    await loadSections();
    await noticeBox('应用失败', errLine(r, '详见系统页日志') + '。分区没有改动。');
    return;
  }
  S.pending = {};
  await loadSections();
  const rf = await shell('sh ' + MOD + '/bin/dtbo-guard.sh refresh 2>&1');
  if (rf.code !== 0) appendLog('DTBO 备份 SHA256 清单刷新失败：' + (rf.stdout || '') + (rf.stderr || ''));
  const after = (await shell('cat /data/obk/restore.conf 2>/dev/null')).stdout;
  const bak = after !== before
    ? '已为当前系统版本导出新的救砖备份，请先把内置存储的 obk_backup 目录拷到电脑。' : '';
  const rfNote = rf.code === 0 ? '' : '（备份 SHA256 清单刷新失败，还原前请检查备份/清单）';
  const rb = await confirmBox('已写入', '改动已写入 dtbo 分区。' + bak + rfNote + '现在重启？重启前请拔掉充电器。');
  if (rb) await shell('svc power reboot || reboot');
}

/* ------------------------------------------------------------ 恒压 ---- */

/* 默认值按机型不同，由 obk 给出，界面不另存一份 */
const CV = [
  ['cv_vol_mv',                '恒压目标电压', 'mV'],
  ['cv_max_ma',                '恒压段限流',   'mA'],
  ['cv_ufcs_max_ma',           'UFCS 最大电流','mA'],
  ['cv_pps_max_ma',            'PPS 最大电流', 'mA'],
  ['cv_inc_step_ma',           '升流步长',     'mA'],
  ['cv_dec_step_ma',           '降流步长',     'mA'],
  ['cv_tc_vol_thr_mv',         '进入涓流电压', 'mV'],
  ['cv_tc_thr_soc',            '进入涓流电量', '%'],
  ['cv_tc_full_ma',            '判满电流',     'mA'],
  ['cv_tc_vol_full_mv',        '判满电压',     'mV'],
  ['cv_batt_full_thr_mv',      '满电电压阈值', 'mV'],
  ['cv_rise_quickstep_thr_mv', '快升上限电压', 'mV'],
  ['cv_rise_wait_thr_mv',      '满速区上限',   'mV'],
  ['cv_curr_inc_wait_cycles',  '升流等待圈数', '圈'],
  ['cv_loop_ms',               '主循环周期',   'ms'],
  ['fake_temp_milli_c',        '伪装温度',     '°C'],
];
const CV_KEYS = CV.map(([k]) => k);
const cvDef = (k) => (S.def[k] !== undefined ? S.def[k] : k === 'fake_temp_milli_c' ? '36000' : '');
const cvCur = (k) => (S.cfg[k] !== undefined && S.cfg[k] !== '' ? S.cfg[k] : cvDef(k));
const isFakeTemp = (k) => k === 'fake_temp_milli_c';
/* fake_temp_milli_c 在配置里是毫摄氏度；界面按 °C 显示/输入 */
const cvCurDisplay = (k) => {
  const raw = cvCur(k);
  if (!isFakeTemp(k)) return raw;
  const n = Number(raw);
  return isFinite(n) ? String(n / 1000) : '';
};
const cvDefDisplay = (k) => {
  const raw = cvDef(k);
  if (!isFakeTemp(k)) return raw;
  const n = Number(raw);
  return isFinite(n) ? String(n / 1000) : '';
};

/* 恒压配置可保存的条件：cfg get 与 cfg defaults 都读取成功，且默认值里
   确实有恒压键。缺一不可——否则界面会把空值当“默认值”，保存时把用户
   配置整批 cfg unset（P1.4）。默认值缺失时只拒绝保存，不改任何配置。 */
function cvCfgReady() {
  if (!S.cfgLoaded || !S.defLoaded) return false;
  const d = S.def || {};
  return CV_KEYS.some((k) => d[k] !== undefined && d[k] !== '');
}

function cvGateMsg() {
  if (!engineAllowsWrite()) {
    if (!S.engine) return '正在检测引擎状态，暂时禁止保存恒压。';
    if (!S.engine.ok) return '引擎状态读取失败，已禁止保存恒压；请重新检测。';
    return '引擎门禁：' + engineShortBlock() + '，已禁止保存恒压。';
  }
  if (!S.cfgTried || cvCfgReady()) return '';
  if (!S.cfgLoaded && !S.defLoaded) return '恒压配置与默认值读取失败，已禁止保存；请点右上角「刷新」重试。';
  if (!S.cfgLoaded) return '恒压配置读取失败，已禁止保存；请点右上角「刷新」重试。';
  if (!S.defLoaded) return '恒压默认值读取失败，已禁止保存；请点右上角「刷新」重试。';
  return '没有读到恒压默认值，已禁止保存；请点右上角「刷新」重试。';
}

/* 保存按钮的最终状态 = 引擎允许写（引擎门禁）且恒压配置已成功读取。
   两处条件每次都一起重算，避免 loadCfg 之后把引擎门禁的禁用冲掉。 */
function syncCvGate() {
  const cvSave = $('#cv-save');
  if (cvSave) cvSave.disabled = !engineAllowsWrite() || !cvCfgReady();
  const warn = $('#cv-warn');
  if (!warn) return;
  const msg = cvGateMsg();
  warn.textContent = msg;
  warn.hidden = !msg;
}

function renderCv() {
  const f = $('#cv-form');
  f.textContent = '';
  CV.forEach(([k, t, u]) => {
    const lb = el('label');
    lb.appendChild(document.createTextNode(t));
    lb.appendChild(el('em', null, k + ' (' + u + ')'));
    const inp = el('input');
    inp.type = 'number';
    inp.id = 'cv-' + k;
    if (isFakeTemp(k)) { inp.step = '0.1'; inp.min = '20'; inp.max = '60'; }
    inp.value = cvCurDisplay(k);
    f.appendChild(lb);
    f.appendChild(inp);
  });
}

async function saveCv() {
  /* 入口校验：配置/默认值没读成功时，表单里的空值不是用户输入，
     绝不能拿它去 cfg unset 清空配置。拒绝保存，不改任何配置。 */
  if (!cvCfgReady()) {
    toast('恒压配置未成功读取，已拒绝保存；请点右上角「刷新」重试');
    syncCvGate();
    return;
  }
  if (await engineDenyWrite('恒压参数保存')) return;
  const set = [], unset = [];
  for (const [k, title] of CV) {
    const inp = $('#cv-' + k);
    if (!inp) { toast('恒压表单尚未就绪，已拒绝保存'); return; }
    const v = inp.value.trim();
    if (!okId(k)) { toast('参数名非法: ' + k); return; }
    if (isFakeTemp(k)) {
      /* 与默认值相同就不落进配置，以后默认值调整时能跟着走 */
      if (v === '' || v === cvDefDisplay(k)) { unset.push(k); continue; }
      const n = Number(v);
      if (!isFinite(n) || n < 20 || n > 60) { toast('“伪装温度”需在 20–60°C'); $('#cv-' + k).focus(); return; }
      const milli = String(Math.round(n * 1000));
      if (milli === cvDef(k)) { unset.push(k); continue; }
      set.push(k + '=' + milli);
      continue;
    }
    if (v === '' || v === cvDef(k)) { unset.push(k); continue; }
    if (!okNum(v)) { toast('“' + title + '” 需要整数'); $('#cv-' + k).focus(); return; }
    set.push(k + '=' + v);
  }
  await exclusive(async () => {
    /* 排队期间可能刷新过配置（读取失败）或引擎状态变化，真正写配置前再校验一次 */
    if (!cvCfgReady()) {
      toast('恒压配置未成功读取，已拒绝保存；请点右上角「刷新」重试');
      syncCvGate();
      return;
    }
    if (await engineDenyWrite('恒压参数保存')) return;
    let r = await obk('cfg unset ' + unset.join(' '));
    if (r.code === 0 && set.length) r = await obk('cfg set ' + set.join(' '));
    if (r.code !== 0) { toast('保存失败'); return; }
    const st = await obkJson('daemon status');
    if (st && st.running) {
      await obk('daemon stop');
      r = await obk('daemon start');
      toast(r.code === 0 ? '已保存，守护已按新参数重启' : '已保存，但守护重启失败');
    } else toast('已保存');
  });
  await loadCfg();
  loadCvLog(true);                 /* 保存后强制刷新守护日志（恒压页此时可见） */
}

async function loadCfg() {
  const g = ++S.cfgGen;
  const rawCfg = await obkJsonStrict('cfg get');
  const rawDef = await obkJsonStrict('cfg defaults');
  if (g !== S.cfgGen) return;               /* 期间又有新的读取，以它为准 */
  /* 读取失败不覆盖上次成功的值，也不拿 {} 冒充配置 */
  if (rawCfg) S.cfg = rawCfg;
  if (rawDef) S.def = rawDef;
  S.cfgLoaded = !!rawCfg;
  S.defLoaded = !!rawDef;
  S.cfgTried = true;
  renderCv();
  syncCvGate();                             /* 失败时禁用保存并提示，刷新/重进本页可重试 */
}

async function loadCvLog(force) {
  if (!force && S.cvLogLoadedAt && Date.now() - S.cvLogLoadedAt < CVLOG_TTL) return;
  if (S.cvLogReq) return S.cvLogReq;
  S.cvLogReq = (async () => {
    const cl = await shell('tail -n 60 /data/obk/daemon.log 2>/dev/null');
    const ds = await obkJson('daemon status');
    const head = ds ? (ds.running ? '守护运行中 pid ' + ds.pid : '守护未运行') : '';
    $('#cv-log').textContent = (head ? head + '\n\n' : '') + (cl.stdout.trim() || '暂无日志');
    S.cvLogLoadedAt = Date.now();
  })().catch(() => {}).finally(() => { S.cvLogReq = null; });
  return S.cvLogReq;
}

/* ------------------------------------------------------------ 系统 ---- */

async function loadSystem(force) {
  if (!force && S.sysLoadedAt && Date.now() - S.sysLoadedAt < SYS_TTL) return;
  if (S.sysReq) return S.sysReq;
  S.sysReq = (async () => {
    const d = await obkJson('avb detect');
    S.detect = d;
    const dl = $('#detect');
    dl.textContent = '';
    const rows = d ? [
      ['AVB 校验',  d.verification === 'enabled' ? '开启' :
                    d.verification === 'disabled' ? '已关闭' : '未知'],
      ['dm-verity', d.verity === 'enabled' ? '开启' :
                    d.verity === 'disabled' ? '已关闭' : '未知'],
      ['dtbo 形态', d.dtbo_form],
      ['dtbo 内容', d.snapshot_dirty ? '已被改动过' : '原厂'],
      ['处理模式',  d.mode + (d.mode_locked ? ' (自动判定)' : '')],
      ['引导状态',  (d.bl_state || '--') + (d.bl_locked ? '，显示已锁定' : '')],
      ['属性伪装',  d.spoof_detected ? '检测到' : '无'],
    ] : [['状态', '读取失败']];
    rows.forEach(([k, v]) => {
      dl.appendChild(el('dt', null, k));
      dl.appendChild(el('dd', null, String(v)));
    });

    const sj = await obkJson('snap info');
    const SRC = { live: '安装时的分区', stock: '官方镜像', backup: '救砖备份', dirty: '已改动过的分区，不等于出厂' };
    /* 救砖备份路径与 service.log 合并成一次 root shell，避免切到系统页连跑 4 条命令 */
    const sh = await shell("sed -n 's/^file=//p' /data/obk/restore.conf 2>/dev/null; echo '" + M_SYS + "'; tail -n 60 /data/obk/service.log 2>/dev/null");
    const raw = String(sh.stdout || '');
    const mi = raw.indexOf(M_SYS);
    const bk = (mi >= 0 ? raw.slice(0, mi) : raw).trim();
    const logText = mi >= 0 ? raw.slice(mi + M_SYS.length) : raw;
    const sd = $('#snap');
    sd.textContent = '';
    const srows = sj ? [
      ['机型', sj.device],
      ['来源', SRC[sj.source] || sj.source],
      ['属性快照', sj.props + ' 条'],
      ['子树快照', sj.trees + ' 条'],
    ] : [['状态', '当前系统版本尚无快照，应用时会自动建立']];
    srows.push(['救砖备份', bk || '尚未导出']);
    srows.forEach(([k, v]) => {
      sd.appendChild(el('dt', null, k));
      sd.appendChild(el('dd', null, String(v)));
    });
    $('#syslog').textContent = logText.trim() || '暂无日志';
    S.sysLoadedAt = Date.now();
  })().catch(() => {}).finally(() => { S.sysReq = null; });
  return S.sysReq;
}

/* 关于页版本号：首次进入关于页时才读；模块版本与 obk 版本合并成一次 shell */
async function loadAbout(force) {
  if (S.aboutLoaded && !force) return;
  let r;
  try {
    r = await shell("sed -n 's/^version=//p' " + MOD + "/module.prop 2>/dev/null; echo \"" +
      M_VER + "\"; " + OBK + ' version');
  } catch (e) { r = { code: -1, stdout: '', stderr: String(e) }; }
  const raw = String((r && r.stdout) || '');
  const at = raw.indexOf(M_VER);
  const modText = (at >= 0 ? raw.slice(0, at) : raw).trim();
  const verText = at >= 0 ? raw.slice(at + M_VER.length).trim() : '';
  const av = $('#about-ver');
  if (av) av.textContent = modText || '--';
  const ao = $('#about-obk');
  if (ao) ao.textContent = r.code === 0 ? (verText.replace(/^obk\s+/, 'v') || '--') : '--';
  S.aboutLoaded = true;
}

async function doRevert() {
  /* 还原写回原厂 dtbo：dtbo 引擎可写；内核优先 + BL 可写 + 非越狱也允许（用于清掉静态规则） */
  await loadEngine(true);
  if (!engineAllowsRevert()) {
    await refuseEngineAction('无法还原 dtbo', 'revert');
    return;
  }
  const ok = await confirmBox('还原为原厂',
    '将把整个 dtbo 还原为原厂内容，包括必需的 LCF 改动，并停掉温度伪装、恒压守护、' +
    '充电限流解除等运行时改动。还原前会校验备份 SHA256；完成后需要重启。');
  if (!ok) return;
  /* 确认框停留期间 BL / cvchg 可能已变化，pre-revert 前再读一次 */
  await loadEngine(true);
  if (!engineAllowsRevert()) {
    await refuseEngineAction('无法还原 dtbo', 'revert');
    return;
  }
  const pre = await shell('sh ' + MOD + '/bin/dtbo-guard.sh pre-revert');
  if (pre.code !== 0) {
    appendLog((pre.stdout || '') + (pre.stderr || ''));
    await noticeBox('拒绝还原', errLine(pre, '备份缺失或 SHA256 校验失败；未执行还原') + '。');
    return;
  }
  let blocked = false;
  const r = await exclusive(async () => {
    /* 排队/校验期间状态也可能变化，调用 obk revert 前最后再校验 */
    await loadEngine(true);
    if (!engineAllowsWrite()) { blocked = true; return { code: 0, stdout: '', stderr: '' }; }
    toast('正在还原');
    return obk('prof revert');
  });
  if (blocked) {
    await refuseEngineAction('无法还原 dtbo', 'revert');
    return;
  }
  if (r.code !== 0) {
    appendLog(r.stdout + r.stderr);
    await noticeBox('还原失败', errLine(r, '详见系统页日志') + '。');
    return;
  }
  S.pending = {};
  await loadSections();
  await loadSystem(true);
  const post = await shell('sh ' + MOD + '/bin/dtbo-guard.sh post-revert');
  const stateOk = !!(S.dtbo && (S.dtbo.reverted || S.dtbo.stock));
  if (post.code !== 0 || !stateOk) {
    appendLog((post.stdout || '') + (post.stderr || '') + '\nobk state reverted=' + (S.dtbo && S.dtbo.reverted) + ' stock=' + (S.dtbo && S.dtbo.stock));
    await noticeBox('还原校验失败', '备份/分区校验未通过，或 obk 未报告已还原；请勿重启，检查系统页日志。');
    return;
  }
  const rb = await confirmBox('已还原并校验', 'dtbo 已回到原厂内容，备份与状态校验通过。现在重启？');
  if (rb) await shell('svc power reboot || reboot');
}

function appendLog(txt) {
  const p = $('#syslog');
  p.textContent = (txt || '').trim() + '\n\n' + p.textContent;
}

/* ------------------------------------------------------------ 轮询 ---- */

let bannerKey = '';
function banner() {
  const b = $('#banner');
  if (!b) return;
  const s = S.status;
  const ddrc = S.sections.find((x) => x.id === 'ddrc');
  let hidden = true, cls = '', text = '';
  if (s) {
    if (num(s.vbat_uv) === null || s.vbat_uv < 0) {
      hidden = false; cls = 'banner warn';
      text = '读不到电池节点，本机可能不是该充电框架机型。';
    } else if (ddrc && ddrc.active && s.vbat_uv > 2800) {
      hidden = false; cls = 'banner bad';
      text = '降容策略尚未生效（当前截止 2S ' + (s.vbat_uv * CELL_SERIES) +
        ' mV / 单节 ' + s.vbat_uv + ' mV）。请断开充电器后重启。';
    } else if (ddrc && ddrc.active) {
      hidden = false; cls = 'banner ok';
      text = '降容策略已解除，放电截止电压 2S ' + (s.vbat_uv * CELL_SERIES) +
        ' mV（单节 ' + s.vbat_uv + ' mV）。';
    }
  }
  const key = (hidden ? '1' : '0') + '|' + cls + '|' + text;
  if (key === bannerKey) return;
  bannerKey = key;
  b.hidden = hidden;
  b.className = cls;
  b.textContent = text;
}


function syncChartTabs(s) {
  const btn = document.querySelector('#chart-pick button[data-k="input"]');
  const note = $('#chart-note');
  const pr = protocolOf(s);
  const nonUsb = s.usb_online === 1 && /(UFCS|VOOC|SVOOC)/.test(pr);
  const ok = !!inputPower(s);
  if (btn && btn.hidden !== !ok) btn.hidden = !ok;
  if (note) {
    note.hidden = !nonUsb;
    const nt = nonUsb ? 'UFCS/私有直充：输入功率不读取；请查看电池功率。握手功率是协议上限，不是实时功率。' : '';
    if (note.textContent !== nt) note.textContent = nt;
  }
  if ((!ok || nonUsb) && S.chartKey === 'input') {
    S.chartKey = 'power';
    $$('#chart-pick button').forEach((b) => b.classList.toggle('on', b.dataset.k === 'power'));
  }
}

async function loadRuntimeState() {
  const r = await shell('sh ' + MOD + '/unthrottle/action.sh');
  const text = ((r.stdout || '') + (r.stderr ? '\n' + r.stderr : '')).trim();
  const el = $('#runReport');
  if (el) el.textContent = text || '读取失败';
  return r;
}

async function runTick() {
  const n = ++S.tickN;
  const withSlow = n % SLOW_EVERY === 0;
  let r;
  try { r = await shell(tickCommand(withSlow)); } catch (e) { return; }
  let p;
  try { p = parseTickResult(r); } catch (e) { return; }
  if (p.obkRc !== undefined && p.obkRc !== '') S.obkRc = Number(p.obkRc) || 0;
  /* dmesg 读空时保留上次缓存（例如一次读失败），不让 PPS/CP 信息凭空消失 */
  if (p.slow !== null && Object.keys(p.slow).length) S.slow = p.slow;
  if (!p.s) return;
  const raw = Object.assign({}, p.s, p.nodes || {});
  S.rawStatus = raw;
  const s = Object.assign({}, raw, S.slow);
  S.status = s;
  try {
    renderRing(s);
    renderMetrics(s);
    renderInfo(s);
    syncChartTabs(s);
    pushSeries(s);
    drawChart();
    banner();
  } catch (e) { /* 单次渲染失败不影响下一轮 */ }
}

/* 同一个 tick 同时只跑一个：定时器与手动刷新撞上时复用进行中的那次，不叠加排队 */
function tick() {
  if (S.tickReq) return S.tickReq;
  S.ticking = true;
  S.tickReq = runTick().catch(() => {}).finally(() => {
    S.ticking = false;
    S.tickReq = null;
  });
  return S.tickReq;
}

/* 首屏后补一次 dmesg（PPS 日志 / cp / WIRED）；之后由 tick 每 SLOW_EVERY 次带上 */
function loadSlowProbe() {
  if (S.slowReq) return S.slowReq;
  S.slowReq = (async () => {
    let r;
    try { r = await shell(CK_DMESG_READ); } catch (e) { return null; }
    if (!r || !String(r.stdout || '').trim()) return null;
    S.slow = parseSlow(r.stdout);
    if (S.rawStatus) {
      const s = Object.assign({}, S.rawStatus, S.slow);
      S.status = s;
      try { renderInfo(s); syncChartTabs(s); } catch (e) { /* 界面失败不影响缓存 */ }
    }
    return S.slow;
  })().catch(() => null).finally(() => { S.slowReq = null; });
  return S.slowReq;
}

function startPolling() {
  if (S.timer !== null) return;
  if (document.hidden || S.view !== 'monitor') return;
  S.timer = setInterval(() => { tick(); }, POLL);
}

function stopPolling() {
  if (S.timer !== null) { clearInterval(S.timer); S.timer = null; }
}

/* 切页：先切 DOM，再在下一帧之后加载数据，避免 root shell 把切页卡住 */
function afterPaint(fn) {
  if (typeof requestAnimationFrame === 'function') {
    requestAnimationFrame(() => setTimeout(fn, 0));
  } else {
    setTimeout(fn, 0);
  }
}

/* 内置引擎视图按可用高度铺满，避免与新导航/底栏重叠 */
function fitEngineView() {
  const v = $('#view-engine');
  if (!v || !v.classList.contains('is-on')) return;
  const top = Math.max(0, v.getBoundingClientRect().top);
  const h = Math.max(360, window.innerHeight - top - 12);
  v.style.height = h + 'px';
}
window.addEventListener('resize', () => { if (S.view === 'engine') fitEngineView(); });

function showView(view, engineTab) {
  if (view === 'engine') {
    if (engineTab !== undefined && engineTab !== null && engineTab !== '') S.engineTab = String(engineTab);
    if (S.engineTab === undefined || S.engineTab === null || S.engineTab === '') S.engineTab = '0';
  }
  $$('.tab').forEach((x) => {
    const tabOn = x.dataset.view === view &&
      (view !== 'engine' || String(x.dataset.engineTab || '0') === String(S.engineTab || '0'));
    x.classList.toggle('is-on', tabOn);
  });
  $$('.view').forEach((x) => x.classList.toggle('is-on', x.id === 'view-' + view));
  S.view = view;
  if (view === 'monitor') {
    startPolling();
    afterPaint(() => { if (S.view === 'monitor') tick(); }); /* 先显示缓存画面，再刷新首帧 */
    return;
  }
  stopPolling();
  if (view === 'engine') {
    if (window.CVCHG && window.CVCHG.main && typeof window.CVCHG.main.applyTab === 'function') {
      window.CVCHG.main.applyTab(parseInt(S.engineTab || '0', 10) || 0);
    }
    afterPaint(() => { if (S.view === 'engine') fitEngineView(); });
    return;
  }
  afterPaint(() => {
    if (S.view !== view) return;
    if (view === 'features') {
      loadEngine(false);                     /* 进页使用 30 秒节流，不强制新增 root shell */
      ensureSections();
      ensureUnthrottle();
    } else if (view === 'charge') {
      if (!S.cfgTried || !cvCfgReady()) {
        loadCfg().then(() => { if (S.view === 'charge') loadCvLog(); }).catch(() => {});
      } else {
        loadCvLog();
      }
    } else if (view === 'system') {
      loadSystem();
    } else if (view === 'about') {
      loadAbout();
    }
  });
}

/* 右上角「刷新」只重读当前页 + 引擎，不再把隐藏页也全量读一遍 */
async function refreshCurrent() {
  await loadEngine(true);
  const v = S.view;
  if (v === 'monitor') {
    await tick();
    await loadSlowProbe();
    const rp = $('#runPanel');
    if (rp && rp.open) await loadRuntimeState();
  } else if (v === 'features') {
    await loadSections();
    await loadUnthrottle();
  } else if (v === 'charge') {
    await loadCfg();
    await loadCvLog(true);
  } else if (v === 'system') {
    await loadSystem(true);
  } else if (v === 'about') {
    await loadAbout(true);
  }
  toast('已刷新');
}

/* ------------------------------------------------------------ 启动 ---- */

/* 左右滑动切页：只认明显水平滑动；不抢控件、横向滚动区、屏幕边缘返回手势。
   不 preventDefault：纵向滚动和输入仍交给 WebView 原生处理。 */
function bindSwipe() {
  const ORDER = ['monitor', 'features', 'charge', 'system', 'about'];
  const IGNORE = 'input,textarea,select,button,a,label,summary,pre,.tabs,.seg,.log,#chart,.modal,.sw';
  const EDGE = 28;                 /* 屏幕左右边缘留给系统返回手势 */
  let tr = null;
  function hasHScroll(node) {
    let n = node;
    while (n && n.nodeType === 1 && n.id !== 'app') {
      if (n.scrollWidth > n.clientWidth + 2) {
        let ox = '';
        try { ox = getComputedStyle(n).overflowX || ''; } catch (e) { ox = ''; }
        if (ox === 'auto' || ox === 'scroll') return true;
      }
      n = n.parentElement;
    }
    return false;
  }
  document.addEventListener('touchstart', (e) => {
    tr = null;
    if (!e.touches || e.touches.length !== 1) return;
    const t = e.touches[0];
    const target = e.target;
    if (!t || !target) return;
    const w = window.innerWidth || document.documentElement.clientWidth || 0;
    if (w && (t.clientX < EDGE || t.clientX > w - EDGE)) return;
    if (target.closest && target.closest(IGNORE)) return;
    if (hasHScroll(target)) return;
    tr = { x: t.clientX, y: t.clientY, t: Date.now() };
  }, { passive: true });
  document.addEventListener('touchcancel', () => { tr = null; }, { passive: true });
  document.addEventListener('touchend', (e) => {
    const s = tr; tr = null;
    if (!s || !e.changedTouches || !e.changedTouches.length) return;
    const t = e.changedTouches[0];
    const dx = t.clientX - s.x, dy = t.clientY - s.y;
    const dt = Date.now() - s.t;
    if (dt > 800 || Math.abs(dx) < 56 || Math.abs(dx) <= Math.abs(dy) * 1.5) return;
    const i = ORDER.indexOf(S.view);
    if (i < 0) return;
    const ni = i + (dx < 0 ? 1 : -1);   /* 左滑=下一页，右滑=上一页；到边界不循环 */
    if (ni < 0 || ni >= ORDER.length) return;
    showView(ORDER[ni]);
  }, { passive: true });
}

function bindTabs() {
  $$('.tab').forEach((t) => {
    t.onclick = () => showView(t.dataset.view, t.dataset.engineTab);
  });
  $$('#chart-pick button').forEach((b) => {
    b.onclick = () => {
      $$('#chart-pick button').forEach((x) => x.classList.remove('on'));
      b.classList.add('on');
      S.chartKey = b.dataset.k;
      drawChart();
    };
  });
  bindSwipe();
}

async function boot() {
  bindTabs();
  S.view = 'monitor';
  if (S.engineTab === undefined) S.engineTab = '0';
  applyEngineGate();                     /* 引擎状态出来前先禁用写类控件，失败也不放开 */
  $('#refresh').onclick = refreshCurrent;
  const recheck = $('#engine-recheck');
  if (recheck) recheck.onclick = async () => {
    try {
      const e = await loadEngine(true);
      if (!e || !e.ok) { toast('引擎状态读取失败'); return; }
      if (e.ENGINE === 'kernel') {
        const coex = !engineCvchgMissing() && e.ENGINE_POLICY === 'coexist' && e.BL_STATE === 'unlocked' && String(e.JAILBREAK) === '0';
        toast((coex ? '共存模式（分区优先）' : '内核引擎') + (engineCvchgMissing() ? ' · 未检测到 cvchg' : ' · cvchg ' + cvchgText(e)));
      } else {
        toast('DTBO 引擎 · ' + (engineAllowsWrite() ? '可写' : '不可写'));
      }
    } catch (err) {
      toast('引擎状态读取失败');
    }
  };
  $('#apply').onclick   = doApply;
  $('#repo-copy').onclick = async () => {
    const url = $('#repo-url').textContent.trim();
    let ok = false;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(url);
        ok = true;
      }
    } catch (e) { ok = false; }
    if (!ok) {
      /* WebView 里 clipboard API 常不可用，退回旧接口 */
      const ta = document.createElement('textarea');
      ta.value = url;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      try { ok = document.execCommand('copy'); } catch (e) { ok = false; }
      document.body.removeChild(ta);
    }
    if (!ok) {
      /* 两条路都不通时，直接把地址选中，用户长按即可走系统复制 */
      try {
        const rg = document.createRange();
        rg.selectNodeContents($('#repo-url'));
        const sel = window.getSelection();
        sel.removeAllRanges();
        sel.addRange(rg);
      } catch (e) { /* 选中失败不影响提示 */ }
    }
    toast(ok ? '地址已复制' : '已选中地址，长按后选复制');
  };
  $('#revert').onclick  = doRevert;
  $('#cv-save').onclick = saveCv;
  $('#ut-save').onclick = saveUtTemp;
  const rp = $('#runPanel');
  if (rp) rp.addEventListener('toggle', function () { if (rp.open) loadRuntimeState(); });
  $('#cv-reset').onclick = async () => {
    /* 默认值没读成功时不要用空值覆盖用户当前的输入 */
    if (!cvCfgReady()) {
      toast('恒压配置未成功读取，暂不能填入默认值；请点右上角「刷新」重试');
      syncCvGate();
      return;
    }
    CV.forEach(([k]) => { $('#cv-' + k).value = cvDefDisplay(k); });
    toast('已填回默认值，仍需点保存');
  };

  /* 首屏只等引擎门禁和第一帧监控；功能/恒压/解限/关于的数据进对应页时再读 */
  const sub0 = $('#subtitle');
  if (sub0) sub0.textContent = 'PLQ110 · Ace6 充电模块';
  await Promise.all([loadEngine(true), tick()]);
  if (S.obkRc === 126 || S.obkRc === 127) {
    /* 模块程序不存在或不可执行：与旧版 obk version 探测失败一致，直接提示并停止轮询 */
    $('#subtitle').textContent = '无法调用 obk';
    $('#banner').hidden = false;
    $('#banner').className = 'banner bad';
    $('#banner').textContent =
      '无法执行模块程序。请确认在支持 WebUI 的管理器中打开，且模块已正确安装。';
    return;
  }
  startPolling();
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) { stopPolling(); return; }
    loadEngine(false);                   /* 回到前台时低频率重读引擎状态（30s 节流） */
    if (S.view === 'monitor') { tick(); startPolling(); } /* 只有监控页才恢复轮询 */
  });
  window.addEventListener('focus', () => { loadEngine(false); });
}

document.addEventListener('DOMContentLoaded', boot);
