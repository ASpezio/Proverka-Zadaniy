// Точка сборки зависимостей без бандлера. Классические скрипты до неё только
// регистрируют оболочку. Браузер связывает граф импортов до первого refresh.
/* @edition checking */
import { createDocumentWorkspace } from "./checking/document-workspace.mjs";
/* @end */
/* @edition journal */
import * as journalCharts from "./journal/charts.mjs";
/* @end */

startApp({
  /* @edition checking */
  createDocumentWorkspace,
  /* @end */
  /* @edition journal */
  journalCharts,
  /* @end */
});
