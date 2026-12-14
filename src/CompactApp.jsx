// Compact view, shown with `--view=compact` (see src-tauri/src/launch.rs).
// Made to stand in for UtilityDeck's own window: one column, and "戻る" instead of a menu.
// Fan control behaves as in the full view (App.jsx); the components are not shared so that
// App.jsx stays untouched.

import { useState, useEffect, useCallback } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { ArrowLeft, Shield } from "lucide-react";
import "./App.css";
import "./CompactApp.css";

const round = (v) => (v != null ? Math.round(v) : null);
const tempColor = (t) => (t != null && t >= 85 ? "#f44336" : "#ff9800");

function Stat({ label, value, unit, color }) {
  return (
    <div className="cg-stat">
      <span className="cg-stat-label">{label}</span>
      <span className="cg-stat-value" style={{ color }}>
        {value != null ? `${value}${unit}` : "N/A"}
      </span>
    </div>
  );
}

// override: null = automatic, number = manual speed in %
function FanControl({ gpu, override, onOverrideChange, unavailableNote }) {
  const isManual = override !== null && override !== undefined;
  const safetyActive = gpu.safety_override_active;
  const sliderVal = isManual ? override : (gpu.fan_speed ?? 50);

  const handleToggle = useCallback(async () => {
    await onOverrideChange(gpu.index, isManual ? null : (gpu.fan_speed ?? 50));
  }, [isManual, gpu.index, gpu.fan_speed, onOverrideChange]);

  const handleSlider = useCallback(async (e) => {
    await onOverrideChange(gpu.index, Number(e.target.value));
  }, [gpu.index, onOverrideChange]);

  if (!gpu.fan_control_available) {
    return <p className="note">{unavailableNote}</p>;
  }

  return (
    <div className="cg-fan">
      <div className="cg-fan-head">
        <span className="metric-label">ファン制御</span>
        <button
          className={`fan-toggle ${isManual && !safetyActive ? "active" : ""}`}
          onClick={handleToggle}
          disabled={safetyActive}
          title={safetyActive ? "温度85°C超えのため安全制御中" : ""}
        >
          {isManual && !safetyActive ? "手動" : "自動"}
        </button>
      </div>
      {isManual && !safetyActive && (
        <>
          <div className="fan-slider-row">
            <input
              type="range" min={0} max={100} value={sliderVal}
              onChange={handleSlider}
              className="fan-slider"
            />
            <span className="fan-slider-val">{sliderVal}%</span>
          </div>
          {gpu.cooldown_secs != null && (
            <p className="note">アイドル {gpu.cooldown_secs}/30秒 — 30秒後に自動に切り替わります</p>
          )}
        </>
      )}
    </div>
  );
}

function GpuSection({ vendor, accent, gpu, load, override, onOverrideChange, unavailableNote }) {
  return (
    <section className="cg-section" style={{ borderLeftColor: accent }}>
      <div className="cg-section-head">
        <span className="cg-name" title={gpu.name}>{vendor} — {gpu.name}</span>
        {gpu.safety_override_active && (
          <span className="safety-badge"><Shield size={11} />安全制御中</span>
        )}
      </div>
      <div className="cg-stats">
        <Stat label="温度" value={round(gpu.temperature)} unit="°C" color={tempColor(gpu.temperature)} />
        <Stat label="負荷" value={load} unit="%" />
        <Stat label="ファン" value={gpu.fan_speed} unit="%" color="#03a9f4" />
        {gpu.fan_rpm != null && <Stat label="回転数" value={gpu.fan_rpm} unit=" RPM" color="#4fc3f7" />}
      </div>
      <FanControl
        gpu={gpu}
        override={override}
        onOverrideChange={onOverrideChange}
        unavailableNote={unavailableNote}
      />
    </section>
  );
}

// The CPU is shown only: HybridGauge has no CPU fan control.
function CpuSection({ cpu }) {
  return (
    <section className="cg-section" style={{ borderLeftColor: "#2196f3" }}>
      <div className="cg-section-head">
        <span className="cg-name" title={cpu.name}>CPU — {cpu.name}</span>
      </div>
      <div className="cg-stats">
        <Stat label="温度" value={round(cpu.package_temp)} unit="°C" color={tempColor(cpu.package_temp)} />
        <Stat label="負荷" value={round(cpu.overall_usage)} unit="%" />
        <Stat label="ファン" value={cpu.fan_rpm} unit=" RPM" color="#03a9f4" />
        {cpu.ram && (
          <Stat label="RAM" value={`${cpu.ram.used_gb.toFixed(1)}/${cpu.ram.total_gb.toFixed(1)}`} unit=" GB" />
        )}
      </div>
    </section>
  );
}

export default function CompactApp() {
  const [metrics, setMetrics] = useState(null);
  const [fanOverrides, setFanOverrides] = useState({});
  const [amdFanOverrides, setAmdFanOverrides] = useState({});
  const [closing, setClosing] = useState(false);

  useEffect(() => {
    let unlisten;
    listen("metrics-update", (event) => {
      const payload = event.payload;
      setMetrics(payload);
      // The backend is the source of truth (cool-down resets, settings restored at start).
      setFanOverrides(Object.fromEntries(payload.nvidia_gpus.map((g) => [g.index, g.fan_override ?? null])));
      setAmdFanOverrides(Object.fromEntries(payload.amd_gpus.map((g) => [g.index, g.fan_override ?? null])));
    }).then((fn) => { unlisten = fn; });
    return () => { if (unlisten) unlisten(); };
  }, []);

  const handleNvidiaChange = useCallback(async (index, speed) => {
    try {
      await invoke("set_fan_speed", { index, speed: speed ?? null });
      setFanOverrides((prev) => ({ ...prev, [index]: speed ?? null }));
    } catch (e) {
      console.error("set_fan_speed failed:", e);
    }
  }, []);

  const handleAmdChange = useCallback(async (index, speed) => {
    try {
      await invoke("set_amd_fan_speed", { index, speed: speed ?? null });
      setAmdFanOverrides((prev) => ({ ...prev, [index]: speed ?? null }));
    } catch (e) {
      console.error("set_amd_fan_speed failed:", e);
    }
  }, []);

  // Same as closing the window: on exit the fans go back to automatic control.
  const handleBack = useCallback(async () => {
    setClosing(true);
    try {
      await invoke("close_window");
    } catch (e) {
      console.error("close_window failed:", e);
      setClosing(false);
    }
  }, []);

  return (
    <div className="cg-app">
      <header className="cg-header">
        <button
          className="cg-back"
          onClick={handleBack}
          disabled={closing}
          title="HybridGaugeを閉じて戻ります。手動設定中のGPUファンは自動に戻ります"
        >
          <ArrowLeft size={14} />
          戻る
        </button>
        <span className="cg-title">HybridGauge</span>
      </header>

      {!metrics ? (
        <div className="loading">センサー初期化中...</div>
      ) : (
        <div className="cg-list">
          {metrics.nvidia_gpus.map((gpu) => (
            <GpuSection
              key={`nvidia-${gpu.index}`}
              vendor="NVIDIA"
              accent="#76b900"
              gpu={gpu}
              load={gpu.utilization_gpu}
              override={fanOverrides[gpu.index] ?? null}
              onOverrideChange={handleNvidiaChange}
              unavailableNote="ファン手動制御: NVIDIAドライバー 520+ が必要です"
            />
          ))}
          {metrics.amd_gpus.map((gpu) => (
            <GpuSection
              key={`amd-${gpu.index}`}
              vendor="AMD"
              accent="#ed1c24"
              gpu={gpu}
              load={round(gpu.utilization_3d)}
              override={amdFanOverrides[gpu.index] ?? null}
              onOverrideChange={handleAmdChange}
              unavailableNote="ファン手動制御: atiadlxx.dll または OverdriveN API が利用不可"
            />
          ))}
          {metrics.nvidia_gpus.length === 0 && metrics.amd_gpus.length === 0 && (
            <p className="note">GPUが検出されませんでした（管理者権限で起動しているか確認してください）</p>
          )}
          <CpuSection cpu={metrics.cpu} />
        </div>
      )}
    </div>
  );
}
