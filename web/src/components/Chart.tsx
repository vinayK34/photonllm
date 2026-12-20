// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

// Thin ECharts wrapper + option builders that apply the mark specs:
// 2px lines, >=8px markers, rounded 4px bar ends, hairline grid, recessive axes,
// crosshair tooltip on lines and per-mark tooltip on bars/dots, one y-axis only.
import { useEffect, useRef } from "react";
import * as echarts from "echarts/core";
import { BarChart, LineChart, ScatterChart } from "echarts/charts";
import { GridComponent, LegendComponent, MarkLineComponent, TooltipComponent } from "echarts/components";
import { CanvasRenderer } from "echarts/renderers";
import type { EChartsCoreOption } from "echarts/core";
import type { ChartTokens } from "../lib/theme";

echarts.use([BarChart, LineChart, ScatterChart, GridComponent, LegendComponent, TooltipComponent, MarkLineComponent, CanvasRenderer]);

export function Chart({ option, height = 240, label }: { option: EChartsCoreOption; height?: number; label: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const inst = useRef<echarts.ECharts | null>(null);
  useEffect(() => {
    if (!ref.current) return;
    inst.current = echarts.init(ref.current, undefined, { renderer: "canvas" });
    const ro = new ResizeObserver(() => inst.current?.resize());
    ro.observe(ref.current);
    return () => {
      ro.disconnect();
      inst.current?.dispose();
      inst.current = null;
    };
  }, []);
  useEffect(() => {
    inst.current?.setOption(option, { notMerge: true });
  }, [option]);
  return <div ref={ref} role="img" aria-label={label} style={{ width: "100%", height }} />;
}

export interface Series {
  name: string;
  data: [number, number | null][];
  /** Fixed categorical slot (0-based); follows the entity. */
  slot?: number;
}

function base(t: ChartTokens, opts: { xName?: string; yName?: string; legend: boolean }) {
  const axisCommon = {
    axisLine: { lineStyle: { color: t.axis } },
    axisTick: { show: false },
    axisLabel: { color: t.textSecondary, fontSize: 11 },
    nameTextStyle: { color: t.textSecondary, fontSize: 11 },
    splitLine: { lineStyle: { color: t.grid, width: 1 } },
  };
  return {
    backgroundColor: "transparent",
    textStyle: { fontFamily: 'system-ui, -apple-system, "Segoe UI", sans-serif' },
    animation: false,
    grid: { left: 56, right: 20, top: opts.legend ? 36 : 16, bottom: opts.xName ? 44 : 28, containLabel: false },
    legend: opts.legend
      ? { top: 0, left: 0, icon: "roundRect", itemWidth: 12, itemHeight: 4, textStyle: { color: t.textSecondary, fontSize: 12 } }
      : { show: false },
    tooltip: {
      backgroundColor: t.surface,
      borderColor: t.axis,
      borderWidth: 1,
      textStyle: { color: t.textPrimary, fontSize: 12 },
      extraCssText: "box-shadow: 0 4px 16px rgba(0,0,0,.25); border-radius: 6px;",
    },
    xAxis: { ...axisCommon, name: opts.xName, nameLocation: "middle", nameGap: 26, splitLine: { show: false } },
    yAxis: { ...axisCommon, name: opts.yName, nameLocation: "end", nameGap: 10, nameTextStyle: { ...axisCommon.nameTextStyle, align: "left" } },
  };
}

/** Line chart over a numeric x axis (time, level, latency…). */
export function lineOption(
  t: ChartTokens,
  series: Series[],
  o: { xName?: string; yName?: string; yFmt?: (v: number) => string; xFmt?: (v: number) => string; markers?: boolean; yMin?: number; step?: boolean },
): EChartsCoreOption {
  const b = base(t, { xName: o.xName, yName: o.yName, legend: series.length >= 2 });
  return {
    ...b,
    tooltip: {
      ...b.tooltip,
      trigger: "axis",
      axisPointer: { type: "line", lineStyle: { color: t.axis, width: 1 } },
      valueFormatter: (v: unknown) => (typeof v === "number" ? (o.yFmt ? o.yFmt(v) : v.toFixed(1)) : "–"),
    },
    xAxis: { ...b.xAxis, type: "value", scale: true, axisLabel: { ...b.xAxis.axisLabel, formatter: o.xFmt } },
    yAxis: { ...b.yAxis, type: "value", min: o.yMin ?? 0, axisLabel: { ...b.yAxis.axisLabel, formatter: o.yFmt } },
    series: series.map((s, i) => {
      const color = t.series[(s.slot ?? i) % t.series.length];
      return {
        name: s.name,
        type: "line",
        data: s.data,
        showSymbol: !!o.markers,
        step: o.step ? "end" : false,
        symbolSize: 8,
        connectNulls: false,
        lineStyle: { width: 2, color },
        itemStyle: { color, borderColor: t.surface, borderWidth: 2 },
        emphasis: { focus: "series" },
      };
    }),
  };
}

/** Single-series histogram from pre-computed bins. */
export function histogramOption(
  t: ChartTokens,
  bins: { x0: number; x1: number; count: number; overflow?: boolean }[],
  o: { xName: string; fmt: (v: number) => string; slot?: number; markers?: { name: string; value: number }[] },
): EChartsCoreOption {
  const b = base(t, { xName: o.xName, yName: "requests", legend: false });
  const color = t.series[o.slot ?? 0];
  return {
    ...b,
    tooltip: {
      ...b.tooltip,
      trigger: "item",
      formatter: (p: { dataIndex: number }) => {
        const bin = bins[p.dataIndex];
        return bin.overflow
          ? `≥ ${o.fmt(bin.x0)} (tail, up to ${o.fmt(bin.x1)})<br/><b>${bin.count}</b>`
          : `${o.fmt(bin.x0)} – ${o.fmt(bin.x1)}<br/><b>${bin.count}</b>`;
      },
    },
    xAxis: {
      ...b.xAxis,
      type: "category",
      data: bins.map((x) => (x.overflow ? `≥${o.fmt(x.x0)}` : o.fmt(x.x0))),
      axisLabel: { ...b.xAxis.axisLabel, hideOverlap: true },
    },
    yAxis: { ...b.yAxis, type: "value", minInterval: 1 },
    series: [
      {
        type: "bar",
        data: bins.map((x) => x.count),
        barCategoryGap: 2,
        barGap: 0,
        itemStyle: { color, borderRadius: [4, 4, 0, 0] },
        emphasis: { itemStyle: { opacity: 0.85 } },
      },
    ],
  };
}

/** Bars over named categories (one series → one color). */
export function barOption(
  t: ChartTokens,
  categories: string[],
  values: (number | null)[],
  o: { yName?: string; fmt: (v: number) => string; slot?: number; highlight?: number },
): EChartsCoreOption {
  const b = base(t, { yName: o.yName, legend: false });
  const color = t.series[o.slot ?? 0];
  return {
    ...b,
    grid: { ...b.grid, bottom: 40 },
    tooltip: { ...b.tooltip, trigger: "item", valueFormatter: (v: unknown) => (typeof v === "number" ? o.fmt(v) : "–") },
    xAxis: { ...b.xAxis, type: "category", data: categories, axisLabel: { ...b.xAxis.axisLabel, interval: 0, overflow: "truncate", width: 110 } },
    yAxis: { ...b.yAxis, type: "value", axisLabel: { ...b.yAxis.axisLabel, formatter: o.fmt } },
    series: [
      {
        type: "bar",
        data: values.map((v, i) => ({
          value: v,
          itemStyle: { color, opacity: o.highlight === undefined || o.highlight === i ? 1 : 0.45 },
          label: { show: o.highlight === i },
        })),
        barMaxWidth: 48,
        barCategoryGap: "30%",
        itemStyle: { borderRadius: [4, 4, 0, 0] },
        label: { show: false, position: "top", color: t.textSecondary, fontSize: 11, formatter: (p: { value: number }) => (p.value == null ? "" : o.fmt(p.value)) },
      },
    ],
  };
}

/** Per-request scatter (one series). */
export function scatterOption(
  t: ChartTokens,
  points: [number, number][],
  o: { xName: string; yName: string; xFmt: (v: number) => string; yFmt: (v: number) => string },
): EChartsCoreOption {
  const b = base(t, { xName: o.xName, yName: o.yName, legend: false });
  return {
    ...b,
    tooltip: {
      ...b.tooltip,
      trigger: "item",
      formatter: (p: { value: [number, number] }) => `${o.xName}: ${o.xFmt(p.value[0])}<br/>${o.yName}: <b>${o.yFmt(p.value[1])}</b>`,
    },
    xAxis: { ...b.xAxis, type: "value", scale: true, axisLabel: { ...b.xAxis.axisLabel, formatter: o.xFmt } },
    yAxis: { ...b.yAxis, type: "value", min: 0, axisLabel: { ...b.yAxis.axisLabel, formatter: o.yFmt } },
    series: [
      {
        type: "scatter",
        data: points,
        symbolSize: 8,
        itemStyle: { color: t.series[0], opacity: 0.75, borderColor: t.surface, borderWidth: 1 },
        emphasis: { itemStyle: { opacity: 1, borderWidth: 2 } },
        large: points.length > 3000,
      },
    ],
  };
}
