/* cvchg WebUI 全局响应式运行状态（统一挂载在 window.CVCHG.state） */
(function (root) {
  "use strict";

  var filterEmpty = true;
  try {
    filterEmpty = root.localStorage.getItem("cvchg_filter_empty_csv") !== "0";
  } catch (e) {
    filterEmpty = true;
  }

  root.CVCHG = root.CVCHG || {};
  root.CVCHG.state = {
    tab: "overview",
    status: null,
    formBaseline: null,
    dirty: false,
    hvUnlocked: false,
    logFilter: "all",
    rawLogs: "",
    reconText: "",
    reconLoaded: false,
    filterEmptyCsv: filterEmpty,
    selectedCsv: "",
    csvRawLines: [],
    csvLoaded: false,
    csvLoading: false,
    csvPoints: [],
    csvDetail: null,
    csvSeries: { power: true, current: true, temp: true, soc: false, vbat: false },
    csvScrubIdx: null,
    csvScrubbing: false,
    busy: false,
    userPinnedHistoryCsv: false,
    lastTopCsv: "",
    lastActiveCsv: "",
    lastCsvListKey: null,
    lastTuningCfgKey: null
  };
})(window);
