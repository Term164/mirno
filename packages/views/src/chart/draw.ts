import { BarChart, CustomChart, LineChart, ScatterChart } from "echarts/charts";
import {
  AriaComponent,
  GridComponent,
  MarkLineComponent,
  TooltipComponent,
} from "echarts/components";
import { init, use, type ECharts } from "echarts/core";
import { SVGRenderer } from "echarts/renderers";

/**
 * The only module that loads the chart library. It is larger than the rest of the main window, so
 * import this file with `import()` when a chart is shown, never at the top of another module.
 */
use([
  BarChart,
  CustomChart,
  LineChart,
  ScatterChart,
  GridComponent,
  AriaComponent,
  MarkLineComponent,
  TooltipComponent,
  SVGRenderer,
]);

export const openChart = (element: HTMLElement): ECharts =>
  init(element, undefined, { renderer: "svg" });
