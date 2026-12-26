// Точка сборки зависимостей без бандлера. Классические скрипты до неё только
// регистрируют оболочку. Браузер связывает граф импортов до первого refresh.
import { mdToHtml } from "./passive-markdown.mjs";
import { showFirstRun } from "./first-run.mjs";
/* @edition checking */
import { createDocumentWorkspace } from "./checking/document-workspace.mjs";
/* @end */
/* @edition journal */
import * as journalCharts from "./journal/charts.mjs";
/* @end */

startApp({
  showFirstRun,
  mdToHtml,
  /* @edition checking */
  createDocumentWorkspace,
  /* @end */
  /* @edition journal */
  journalCharts,
  /* @end */
});
