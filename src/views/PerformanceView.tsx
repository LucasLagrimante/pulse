/** Desempenho: view extraída do shell (P0-1), sem estado próprio — recebe tudo por props. */
import { lazy, Suspense } from "react";
import { diskCapacityColor, diskHealthTagClass, formatByteRate, formatCapacity, getDiskCapacityHealth, metric } from "../appShared";
import type { Performance, PerformanceDevices, SystemOverview, ThermalSensor } from "../appShared";
import type { HardwareTelemetrySnapshot, PerformanceGroup, TelemetryMetric, TelemetryPreferences } from "../telemetry";

/** O painel de Desempenho (1.414 linhas) só carrega na aba — era 7% do chunk de entrada. */
const PerformanceModule = lazy(() =>
  import("../PerformanceModule").then(module => ({ default: module.PerformanceModule })),
);

export type PerformanceViewProps = {
  activeArea: string;
  cpuChartLoading: boolean;
  cpuHistory: number[];
  cpuSensor: ThermalSensor | undefined;
  devices: PerformanceDevices | undefined;
  downloadHistory: number[];
  gpuChartLoading: boolean;
  gpuHistory: number[];
  gpuSensor: ThermalSensor | undefined;
  hardwareTelemetry: HardwareTelemetrySnapshot | null;
  metricHistories: Record<string, number[]>;
  otherSensors: ThermalSensor[];
  overview: SystemOverview | undefined;
  perfSelectedGroup: PerformanceGroup | null;
  performance: Performance | undefined;
  ramChartLoading: boolean;
  ramHistory: number[];
  telemetryPrefs: TelemetryPreferences;
  unifiedMetrics: TelemetryMetric[];
  updateTelemetryPrefs: (next: TelemetryPreferences) => void;
  uploadHistory: number[];
  setPerfSelectedGroup: (value: PerformanceGroup | null) => void;
};

export function PerformanceView({ activeArea, cpuChartLoading, cpuHistory, cpuSensor, devices, downloadHistory, gpuChartLoading, gpuHistory, gpuSensor, hardwareTelemetry, metricHistories, otherSensors, overview, perfSelectedGroup, performance, ramChartLoading, ramHistory, telemetryPrefs, unifiedMetrics, updateTelemetryPrefs, uploadHistory, setPerfSelectedGroup }: PerformanceViewProps) {
  return (
    <>
        {activeArea === "Desempenho" && (
          <Suspense fallback={null}>
          <PerformanceModule
            overview={overview ?? null}
            performance={performance ?? null}
            devices={devices ?? null}
            hardwareTelemetry={hardwareTelemetry}
            unifiedMetrics={unifiedMetrics}
            metricHistories={metricHistories}
            preferences={telemetryPrefs}
            onUpdatePreferences={updateTelemetryPrefs}
            selectedGroup={perfSelectedGroup}
            onSelectGroup={setPerfSelectedGroup}
            cpuHistory={cpuHistory}
            ramHistory={ramHistory}
            gpuHistory={gpuHistory}
            downloadHistory={downloadHistory}
            uploadHistory={uploadHistory}
            cpuChartLoading={cpuChartLoading}
            ramChartLoading={ramChartLoading}
            gpuChartLoading={gpuChartLoading}
            cpuSensor={cpuSensor}
            gpuSensor={gpuSensor}
            otherSensors={otherSensors}
            metricFmt={metric}
            formatByteRate={formatByteRate}
            formatCapacity={formatCapacity}
            diskCapacityColor={diskCapacityColor}
            getDiskCapacityHealth={getDiskCapacityHealth}
            diskHealthTagClass={diskHealthTagClass}
          />
          </Suspense>
        )}
    </>
  );
}
