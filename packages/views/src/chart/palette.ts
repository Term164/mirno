export interface ChartPalette {
  ink: string;
  muted: string;
  rule: string;
  surface: string;
  accent: string;
  info: string;
  review: string;
  fontFamily: string;
}

/** What every drawing has: the text, the tooltip and how it moves. */
export function baseOption(palette: ChartPalette, animate: boolean) {
  const textStyle = { color: palette.ink, fontFamily: palette.fontFamily, fontSize: 12 };
  return {
    animation: animate,
    animationDuration: 200,
    animationDurationUpdate: 200,
    textStyle,
    // Needed for the patterns. The chart has a summary of its own, which this text would replace.
    aria: { enabled: true, label: { enabled: false } },
    // Dates are drawn as the database gave them. The clock of this computer has no part in it.
    useUTC: true,
    tooltip: {
      trigger: "item",
      confine: true,
      backgroundColor: palette.surface,
      borderColor: palette.rule,
      textStyle,
    },
  };
}

/** The lines of a tooltip, from names and values that are data and never markup. */
export function tooltipText(lines: readonly string[]): string {
  const escaped = (text: string) => text.replace(/[&<>"']/g, (sign) => `&#${sign.charCodeAt(0)};`);
  return lines.map(escaped).join("<br>");
}

export const emphasised = (palette: ChartPalette) => ({
  color: palette.ink,
  fontFamily: palette.fontFamily,
  fontWeight: 600,
});

/** The line at zero. */
export const zeroLine = (palette: ChartPalette, axis: "xAxis" | "yAxis") => ({
  markLine: {
    silent: true,
    symbol: "none",
    label: { show: false },
    lineStyle: { color: palette.ink, width: 1.5, type: "solid" },
    data: [{ [axis]: 0 }],
  },
});
