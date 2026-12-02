import AppKit
import SwiftUI

@MainActor
final class EndocrineDashboardLocalState: ObservableObject {
    /// Optional scrubbed day (1.0..28.0) when the user clicks/drags on the 28-day chart to inspect another day
    @Published var inspectedDay: Double? = nil
    @Published var showE2: Bool = true
    @Published var showP4: Bool = true
    @Published var showLH: Bool = true
    @Published var showFSH: Bool = true
    @Published var showBBT: Bool = true
    @Published var showReferences: Bool = false
    /// Past time window for the REAL recorded sleep & energy chart (1h / 6h / 24h)
    @Published var sleepHistoryRangeHours: Double = 6.0
}

/// Exact Swift mirror of `pet-endocrine` v3.0 clinical reference curves (Stricker 2006, Bäckström 2014,
/// Clow 2010, Borbély 2022, Mehta & Prasad 2015, Jasinski 2024, Goodale 2019, Schmalenberger 2019,
/// Baker & Lee 2018/2022, Somers 1993) so every interactive chart matches the Rust kernel 1:1!
enum EndocrineCurveMath {
    struct HpgPoint {
        let day: Double
        let e2: Double         // pg/mL (25..350)
        let p4: Double         // ng/mL (0.2..16.5)
        let lh: Double         // mIU/mL (4..52)
        let fsh: Double        // mIU/mL (3..14)
        let allo: Double       // nM (0.3..4.2)
        let withdrawal: Double // 0..1
        let bbt: Double        // °C (36.35..36.85)
    }

    struct CircadianPoint {
        let hour: Double
        let cortisolBase: Double   // ug/dL (2..22)
        let melatonin: Double      // pg/mL (2..70)
        let testosterone: Double   // ng/dL (18..68)
    }

    struct CardiacPoint {
        let day: Double
        let rhr: Double      // bpm (~60..72)
        let hrv: Double      // RMSSD ms (~38..72)
        let resp: Double     // breaths/min (~12..16)
    }

    struct SleepCyclePoint {
        let spindles: Double       // 0..1 (N2 P4/ALLO GABA-A spindle density)
        let fragmentation: Double  // 0..1 (withdrawal + menstrual discomfort + BBT)
        let remRatioMult: Double   // 0.76..1.06
        let sleepGate: Double      // 0..1 (Process C melatonin thermoregulatory gate)
    }

    private static func sigmoid(_ x: Double) -> Double {
        1.0 / (1.0 + exp(-x))
    }

    private static func p4At(_ x: Double) -> Double {
        let val = 0.35 + 15.6
            * exp(-pow(x - 21.0, 2) / 12.5)
            * sigmoid(1.4 * (x - 14.4))
            * sigmoid(1.5 * (27.2 - x))
        return min(max(val, 0.2), 18.5)
    }

    static func hpg(day dRaw: Double) -> HpgPoint {
        let d = min(max(dRaw, 1.0), 28.95)
        let e2 = min(max(
            36.0
                + 275.0 * exp(-pow(d - 12.8, 2) / 5.2)
                + 142.0 * exp(-pow(d - 21.2, 2) / 13.5)
                + 22.0 * exp(-pow(d - 9.2, 2) / 6.0),
            22.0), 360.0)
        let p4 = p4At(d)
        let p4Prev = p4At(max(1.0, d - 0.5))
        let p4Next = p4At(min(28.95, d + 0.5))
        let lh = min(max(
            5.4 + 44.5 * exp(-pow(d - 13.8, 2) / 0.48) + 1.4 * exp(-pow(d - 11.5, 2) / 9.0),
            3.0), 56.0)
        let fsh = min(max(
            3.6
                + 5.1 * exp(-pow(d - 3.5, 2) / 7.5)
                + 9.2 * exp(-pow(d - 13.9, 2) / 0.75)
                + 2.2 * exp(-pow(d - 28.0, 2) / 4.0),
            2.5), 16.0)
        let allo = min(max(0.30 + 0.24 * p4Prev, 0.25), 4.5)
        let dp4 = p4Next - p4Prev
        let withdrawal = d >= 22.5 ? min(max(max(0.0, -dp4) / 3.0, 0.0), 1.0) : 0.0
        let bbt = 36.38 + 0.42 * pow(min(max(p4 / 16.0, 0.0), 1.1), 0.65)
        return HpgPoint(day: d, e2: e2, p4: p4, lh: lh, fsh: fsh, allo: allo, withdrawal: withdrawal, bbt: bbt)
    }

    private static func circDiff(_ a: Double, _ b: Double) -> Double {
        let d = abs(a - b)
        return d > 12.0 ? 24.0 - d : d
    }

    static func circadian(hour hRaw: Double, cycleDay d: Double) -> CircadianPoint {
        let h = hRaw.truncatingRemainder(dividingBy: 24.0)
        let hh = h < 0 ? h + 24.0 : h
        let dhCar = circDiff(hh, 8.3)
        let dhAft = circDiff(hh, 14.0)
        let dhDawn = circDiff(hh, 6.0)
        let cort = min(max(
            3.0
                + 15.2 * exp(-(dhCar * dhCar) / 5.5)
                + 6.2 * exp(-(dhAft * dhAft) / 18.0)
                + 1.8 * exp(-(dhDawn * dhDawn) / 2.5),
            2.2), 22.0)

        let dhMel = circDiff(hh, 2.5)
        let mel = min(max(2.4 + 63.0 * exp(-(dhMel * dhMel) / 8.8), 2.0), 72.0)

        let dhTam = circDiff(hh, 8.5)
        let dhTpm = circDiff(hh, 15.5)
        let tDiurnal = 25.0 + 11.5 * exp(-(dhTam * dhTam) / 16.0) + 4.5 * exp(-(dhTpm * dhTpm) / 24.0)
        let ovSurge = 1.0 + 0.30 * exp(-pow(d - 13.5, 2) / 6.5)
        let test = min(max(tDiurnal * ovSurge, 15.0), 68.0)
        return CircadianPoint(hour: hh, cortisolBase: cort, melatonin: mel, testosterone: test)
    }

    static func cardiacBaseline(day dRaw: Double, hour hRaw: Double) -> CardiacPoint {
        let d = min(max(dRaw, 1.0), 28.95)
        let h = hRaw.truncatingRemainder(dividingBy: 24.0)
        let hh = h < 0 ? h + 24.0 : h
        let p = hpg(day: d)
        let bbtDelta = max(0.0, p.bbt - 36.38)
        let p4Norm = min(max(p.p4 / 16.0, 0.0), 1.1)
        let follicularDip = -1.1 * exp(-pow(d - 5.2, 2) / 14.0)
        let lateLutealPeak = 1.35 * exp(-pow(d - 25.5, 2) / 9.5)
        let cycleHrShift = follicularDip + 2.3 * p4Norm + 3.2 * bbtDelta + lateLutealPeak

        let dhNadir = circDiff(hh, 3.5)
        let dhDay = circDiff(hh, 13.5)
        let circHrShift = -4.2 * exp(-(dhNadir * dhNadir) / 12.0) + 1.6 * exp(-(dhDay * dhDay) / 28.0)
        let rhr = min(max(64.4 + cycleHrShift + circHrShift, 56.0), 76.0)

        let cycleHrvShift = 4.5 * exp(-pow(d - 6.5, 2) / 22.0) - 8.5 * p4Norm - 9.5 * p.withdrawal
        let circHrvShift = 7.5 * exp(-(dhNadir * dhNadir) / 13.0) - 2.2 * exp(-(dhDay * dhDay) / 24.0)
        let hrv = min(max(58.0 + cycleHrvShift + circHrvShift, 32.0), 82.0)

        let resp = min(max(13.8 + 1.15 * p4Norm - 1.2 * exp(-(dhNadir * dhNadir) / 14.0), 11.5), 16.5)
        return CardiacPoint(day: d, rhr: rhr, hrv: hrv, resp: resp)
    }

    static func sleepCycle(day dRaw: Double, hour hRaw: Double) -> SleepCyclePoint {
        let d = min(max(dRaw, 1.0), 28.95)
        let h = hRaw.truncatingRemainder(dividingBy: 24.0)
        let hh = h < 0 ? h + 24.0 : h
        let p = hpg(day: d)
        let circ = circadian(hour: hh, cycleDay: d)

        let alloNorm = min(max((p.allo - 0.35) / 3.8, 0.0), 1.0)
        let p4Norm = min(max(p.p4 / 16.0, 0.0), 1.0)
        let spindles = min(max(0.32 + 0.42 * alloNorm * (1.0 - 0.55 * p.withdrawal) + 0.14 * p4Norm, 0.20), 0.96)

        let menDiscomfort: Double = d <= 4.8
            ? 0.22 * max(0.35, sin(.pi * min(max((d - 1.0) / 3.8, 0.0), 1.0)))
            : 0.0
        let bbtDrag = min(max((p.bbt - 36.45) / 0.40, 0.0), 1.0) * 0.12
        let frag = min(max(0.07 + 0.34 * p.withdrawal + menDiscomfort + bbtDrag, 0.05), 0.72)
        let remMult = min(max(1.03 - 0.17 * p4Norm - 0.08 * p.withdrawal, 0.76), 1.06)

        let melNorm = min(max((circ.melatonin - 3.0) / 62.0, 0.0), 1.0)
        let dhNight = circDiff(hh, 2.5)
        let dhSiesta = circDiff(hh, 14.2)
        let wave = 0.72 * exp(-(dhNight * dhNight) / 10.5) + 0.22 * exp(-(dhSiesta * dhSiesta) / 3.8)
        let gate = min(max(0.08 + 0.52 * melNorm + 0.40 * wave - 0.08 * bbtDrag, 0.02), 0.98)
        return SleepCyclePoint(spindles: spindles, fragmentation: frag, remRatioMult: remMult, sleepGate: gate)
    }

    /// Clean PQRST clinical ECG voltage waveform for beat phase in `[0.0, 1.0)`.
    static func ecgVoltage(phase u: Double) -> Double {
        let pWave = 0.14 * exp(-pow((u - 0.16) / 0.032, 2.0))
        let qDip = -0.15 * exp(-pow((u - 0.265) / 0.011, 2.0))
        let rSpike = 1.00 * exp(-pow((u - 0.290) / 0.013, 2.0))
        let sDip = -0.26 * exp(-pow((u - 0.318) / 0.014, 2.0))
        let tWave = 0.28 * exp(-pow((u - 0.50) / 0.055, 2.0))
        return pWave + qDip + rSpike + sDip + tWave
    }

    /// Evaluates hormone- & cortisol-modulated ultradian 8-hour nocturnal sleep hypnogram (hours 0..8, 23:00 -> 07:00).
    /// Returns numeric stage level: 4 = Wake, 3 = REM, 2 = N1, 1 = N2, 0 = N3 (SWS).
    static func hypnogramLevel(
        nightHour t: Double,
        spindles: Double,
        fragmentation: Double,
        cortisolStress: Double,
        remMult: Double
    ) -> Int {
        // Sleep onset latency (longer with high fragmentation / cortisol)
        let onset = 0.16 + fragmentation * 0.28 + cortisolStress * 0.22
        if t < onset { return 4 }
        if t > 7.82 { return 4 }

        // Micro-arousals driven by P4 withdrawal / cortisol (Buckley & Schatzberg 2005; Baker & Lee 2018)
        let arousalRisk = fragmentation + cortisolStress * 0.45
        if arousalRisk > 0.38 {
            if abs(t - 3.05) < 0.09 { return 4 }
            if arousalRisk > 0.56 && abs(t - 5.45) < 0.10 { return 4 }
        }

        // 5 ultradian 90-minute (1.5h) cycles across 8 hours
        let cycleIdx = Int(floor((t - onset) / 1.5))
        let frac = ((t - onset).truncatingRemainder(dividingBy: 1.5)) / 1.5

        // First two cycles rich in N3 SWS (suppressed when cortisol_stress is high!);
        // Later cycles progressively expand REM (slightly trimmed when luteal BBT is high)
        let remFraction = min(0.42, (0.12 + Double(cycleIdx) * 0.065) * remMult)
        let swsFraction = max(0.0, (cycleIdx == 0 ? 0.40 : (cycleIdx == 1 ? 0.30 : (cycleIdx == 2 ? 0.14 : 0.0)))
            * (1.0 - cortisolStress * 0.55 - fragmentation * 0.25))
        let n1End = 0.08 + fragmentation * 0.06
        let n2BeforeSws = n1End + 0.16 + spindles * 0.10
        let swsEnd = min(1.0 - remFraction - 0.08, n2BeforeSws + swsFraction)
        let remStart = max(swsEnd + 0.06, 1.0 - remFraction)

        if frac < n1End { return 2 }               // N1
        if frac < n2BeforeSws { return 1 }         // N2 (spindle-rich)
        if frac < swsEnd && swsFraction > 0.04 { return 0 } // N3 SWS
        if frac < remStart { return 1 }            // N2
        return 3                                   // REM
    }

    static func phaseDisplay(day d: Double) -> (name: String, color: Color, note: String) {
        if d < 6.0 {
            return ("行经期", Color(red: 0.92, green: 0.34, blue: 0.45), "E2/P4 双低，静息心率回落但体力上限下调、睡眠易受轻度不适干扰，对温柔陪伴与热饮最受用")
        } else if d < 13.0 {
            return ("卵泡期", Color(red: 0.20, green: 0.58, blue: 0.94), "雌二醇攀升 × 高 HRV 迷走张力：静息心率清爽、睡眠修复效率高，多巴胺与认知熵稳步上扬")
        } else if d < 16.5 {
            return ("排卵窗", Color(red: 0.95, green: 0.62, blue: 0.12), "E2/LH/睾酮同步达峰：灵感、探索熵、语调清亮度与动效活力均处周期高位")
        } else if d < 24.5 {
            return ("黄体中期", Color(red: 0.56, green: 0.38, blue: 0.92), "孕酮/ALLO(GABA-A) 升高：体温 +0.4°C、静息心率 +2~3 bpm、N2 睡眠纺锤波显著增强，偏安静黏人深聊")
        } else {
            return ("黄体晚期(经前)", Color(red: 0.92, green: 0.44, blue: 0.32), "孕酮/ALLO 快速撤退：静息心率达峰 (+4 bpm)、HRV 回落、睡眠易碎片化，情绪略敏感且馋甜热饮")
        }
    }
}

/// Interactive Human Neuroendocrine × Autonomic Heartbeat × Sleep Architecture Dashboard.
struct EndocrineDashboardView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @ObservedObject var local: EndocrineDashboardLocalState

    private let colorE2 = Color(red: 0.95, green: 0.28, blue: 0.48)
    private let colorP4 = Color(red: 0.55, green: 0.36, blue: 0.96)
    private let colorLH = Color(red: 0.96, green: 0.62, blue: 0.08)
    private let colorFSH = Color(red: 0.08, green: 0.66, blue: 0.78)
    private let colorBBT = Color(red: 0.88, green: 0.38, blue: 0.70)
    private let colorCort = Color(red: 0.92, green: 0.38, blue: 0.14)
    private let colorMel = Color(red: 0.33, green: 0.32, blue: 0.88)
    private let colorTest = Color(red: 0.08, green: 0.70, blue: 0.46)
    private let colorHeart = Color(red: 0.95, green: 0.24, blue: 0.42)
    private let colorHrv = Color(red: 0.10, green: 0.72, blue: 0.64)

    var body: some View {
        let snap = client.snapshot
        let liveDay = min(max(snap.cycle_day, 1.0), Double(max(21, snap.cycle_length_days)))
        let displayDay = local.inspectedDay ?? liveDay
        let displayHpg = EndocrineCurveMath.hpg(day: displayDay)
        let phaseInfo = EndocrineCurveMath.phaseDisplay(day: displayDay)

        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                headerBanner(snap: snap, liveDay: liveDay, displayDay: displayDay, phaseInfo: phaseInfo)
                situationAndMediaCard()
                cardiacAutonomicCard(snap: snap, liveDay: liveDay, displayDay: displayDay)
                sleepArchitectureCard(snap: snap, displayDay: displayDay)
                menstrualHpgChartCard(snap: snap, liveDay: liveDay, displayDay: displayDay, displayHpg: displayHpg)
                circadianHpaChartCard(snap: snap, liveDay: liveDay)
                gutBrainMetabolicCard(snap: snap)
                wholeBodyCouplingCard(snap: snap)
                scientificReferencesCard()
            }
            .padding(16)
        }
        .frame(minWidth: 780, minHeight: 720)
        .background(Color(NSColor.windowBackgroundColor))
    }

    // MARK: - Header Banner & Interactive Cycle + Sleep/Circadian Controls

    private func headerBanner(
        snap: ModulatorSnapshot,
        liveDay: Double,
        displayDay: Double,
        phaseInfo: (name: String, color: Color, note: String)
    ) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 12) {
                if let img = spriteBank.sprite(forId: snap.avatar_pose_hint)?.image
                    ?? spriteBank.sprite(for: .active_happy)?.image {
                    Image(nsImage: img)
                        .resizable()
                        .interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: 54, height: 54)
                }

                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) {
                        Text("\(config.petName) · 神经内分泌 × 心跳与睡眠监测")
                            .font(.system(size: 16, weight: .bold, design: .rounded))
                        Text(phaseInfo.name)
                            .font(.system(size: 11, weight: .bold, design: .rounded))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(phaseInfo.color.opacity(0.16), in: Capsule())
                            .foregroundStyle(phaseInfo.color)
                        sleepStageBadge(snap.sleep_stage)
                        if local.inspectedDay != nil {
                            Text("预览第 \(Int(displayDay.rounded())) 天")
                                .font(.system(size: 10.5, weight: .semibold))
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(Color.orange.opacity(0.18), in: Capsule())
                                .foregroundStyle(.orange)
                        }
                    }

                    HStack(spacing: 12) {
                        Label(String(format: "第 %.1f / %d 天", liveDay, snap.cycle_length_days), systemImage: "calendar.circle.fill")
                        Label(String(format: "BBT %.2f°C", snap.basal_body_temp_c), systemImage: "thermometer.medium")
                        Label(String(format: "HRV %.0f ms", snap.hrv_rmssd_ms), systemImage: "waveform.path.ecg")
                        Label(String(format: "呼吸 %.1f/分", snap.respiratory_rate_bpm), systemImage: "lungs.fill")
                        Label(snap.mindset_state.isEmpty ? snap.lovheim_affect : snap.mindset_state, systemImage: "brain.head.profile")
                    }
                    .font(.system(size: 11, design: .rounded))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                }

                Spacer()

                // Live BPM pulsing heart readout synced to exact live `heart_rate_bpm`!
                PulsingHeartBadge(bpm: snap.heart_rate_bpm, hrv: snap.hrv_rmssd_ms, color: colorHeart)
            }

            // Live behavioral causation callout
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "waveform.path.ecg")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(phaseInfo.color)
                    .padding(.top, 1)
                Text(local.inspectedDay == nil
                     ? (snap.endocrine_behavior_summary.isEmpty ? phaseInfo.note : snap.endocrine_behavior_summary)
                     : "【第 \(Int(displayDay.rounded())) 天预测】\(phaseInfo.note)")
                    .font(.system(size: 11.8, design: .rounded))
                    .foregroundStyle(.primary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(phaseInfo.color.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))

            // Row 1: Quick Menstrual Phase Simulator
            HStack(spacing: 6) {
                Text("切换经期:")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                phaseJumpButton("🩸 行经 D2", day: 2)
                phaseJumpButton("🌱 卵泡 D10", day: 10)
                phaseJumpButton("✨ 排卵峰 D14", day: 14)
                phaseJumpButton("🌙 黄体峰 D21", day: 21)
                phaseJumpButton("🍫 经前撤退 D27", day: 27)
                Spacer()
                if local.inspectedDay != nil {
                    Button("回到实时") {
                        local.inspectedDay = nil
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
                }
            }

            // Row 2: Quick Sleep & Circadian Hour Simulator
            HStack(spacing: 6) {
                Text("睡眠与昼夜:")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                actionChip("💤 哄睡 N1→N3", active: snap.sleep_stage == "N1" || snap.sleep_stage == "N2" || snap.sleep_stage == "N3", color: colorMel) {
                    client.sendCommand(["action": "trigger_sleep"])
                }
                actionChip("✨ 体验做梦 REM", active: snap.sleep_stage == "REM", color: colorP4) {
                    client.sendCommand(["action": "trigger_dream_analysis"])
                }
                actionChip("☀️ 唤醒", active: snap.sleep_stage == "Wake", color: .orange) {
                    client.sendCommand(["action": "trigger_wake"])
                }
                Divider().frame(height: 12)
                actionChip("🌅 晨间 CAR 08:20", active: abs(snap.circadian_local_hour - 8.3) < 0.35, color: colorCort) {
                    client.sendCommand(["action": "set_circadian_hour", "hour": 8.33])
                }
                actionChip("☀️ 午后 14:30", active: abs(snap.circadian_local_hour - 14.5) < 0.35, color: .blue) {
                    client.sendCommand(["action": "set_circadian_hour", "hour": 14.5])
                }
                actionChip("🌙 深夜 02:30", active: abs(snap.circadian_local_hour - 2.5) < 0.35, color: .indigo) {
                    client.sendCommand(["action": "set_circadian_hour", "hour": 2.5])
                }
                actionChip("🕒 实时时钟", active: false, color: .secondary) {
                    client.sendCommand(["action": "set_circadian_hour", "hour": NSNull()])
                }
                Spacer()
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Card 0: L4 Situation Cognition, Attention Token Budget, Media Agency & Privacy Gate

    private func situationAndMediaCard() -> some View {
        let sit = client.situationState
        let media = client.mediaCompanion
        let confPct = Int((sit.confidence * 100.0).rounded())
        let flowPct = Int((sit.flowDepth * 100.0).rounded())
        let intrPct = Int((sit.interruptibility * 100.0).rounded())
        let confColor: Color = sit.confidence >= 0.72
            ? Color(red: 0.14, green: 0.72, blue: 0.45)
            : (sit.confidence >= 0.45 ? Color(red: 0.94, green: 0.62, blue: 0.14) : .secondary)

        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("L4 持续情景认知 · 注意力门控与音视频共赏", systemImage: "brain.head.profile")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                if sit.isPrivacyPaused {
                    Text("🙈 隐私暂停中")
                        .font(.system(size: 10.5, weight: .bold, design: .rounded))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Color.orange.opacity(0.18), in: Capsule())
                        .foregroundStyle(.orange)
                } else {
                    Text("注意力预算 \(sit.attentionBudgetUsedHour)/\(sit.attentionBudgetLimitHour) 次/小时")
                        .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Color.blue.opacity(0.12), in: Capsule())
                        .foregroundStyle(.blue)
                }
            }

            if sit.isPrivacyPaused {
                Text("当前已开启上游隐私硬闸门（闭眼捂耳）：所有窗口 OCR、视频关键帧、系统音频转写和情景推理均已暂停。")
                    .font(.system(size: 11.5, design: .rounded))
                    .foregroundStyle(.secondary)
            } else {
                VStack(alignment: .leading, spacing: 5) {
                    HStack(alignment: .top, spacing: 8) {
                        Text("当前在做什么:")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.secondary)
                            .frame(width: 82, alignment: .leading)
                        Text(sit.currentActivity.isEmpty ? "正在建立桌面轨迹观察…" : sit.currentActivity)
                            .font(.system(size: 11.5, weight: .medium, design: .rounded))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if !sit.inferredGoal.isEmpty {
                        HStack(alignment: .top, spacing: 8) {
                            Text("推断目标:")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(.secondary)
                                .frame(width: 82, alignment: .leading)
                            Text(sit.inferredGoal)
                                .font(.system(size: 11.5, design: .rounded))
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    if !sit.completedSteps.isEmpty {
                        HStack(alignment: .top, spacing: 8) {
                            Text("近期推进:")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(.secondary)
                                .frame(width: 82, alignment: .leading)
                            Text(sit.completedSteps.joined(separator: " · "))
                                .font(.system(size: 11, design: .rounded))
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    if !sit.activeBlockers.isEmpty {
                        HStack(alignment: .top, spacing: 8) {
                            Text("观察到卡点:")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(.orange)
                                .frame(width: 82, alignment: .leading)
                            Text(sit.activeBlockers.joined(separator: "；"))
                                .font(.system(size: 11, weight: .medium, design: .rounded))
                                .foregroundStyle(.orange)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 10, style: .continuous))

                if !sit.workstreams.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("主人手头的几条线")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.secondary)
                        ForEach(Array(sit.workstreams.enumerated()), id: \.offset) { _, w in
                            workstreamRow(w)
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                }

                HStack(spacing: 12) {
                    Text("判断把握度: \(confPct)%")
                        .font(.system(size: 11, weight: .semibold, design: .rounded))
                        .foregroundStyle(confColor)
                    Text("主人心流深度: \(flowPct)%")
                        .font(.system(size: 11, weight: .medium, design: .rounded))
                        .foregroundStyle(.secondary)
                    Text("适合搭话度: \(intrPct)%")
                        .font(.system(size: 11, weight: .medium, design: .rounded))
                        .foregroundStyle(.secondary)
                    Spacer()
                }
            }

            Divider()

            HStack(spacing: 6) {
                let mediaLabel: String = {
                    switch media.mode {
                    case "music": return "🎧 听歌共赏中 (\(media.invitedByHost ? "邀请" : "自主"))"
                    case "video": return "🍿 看视频共赏中 (\(media.invitedByHost ? "邀请" : "自主"))"
                    default: return "👂 音视频共赏：未加入（自主决定中）"
                    }
                }()
                Text(mediaLabel)
                    .font(.system(size: 11, weight: .semibold, design: .rounded))
                Spacer()
                actionChip("🎵 一起听歌", active: media.mode == "music", color: Color(red: 0.20, green: 0.62, blue: 0.96)) {
                    client.setMediaCompanion(mode: "music", invited: true)
                }
                actionChip("🍿 一起看视频", active: media.mode == "video", color: Color(red: 0.62, green: 0.42, blue: 0.96)) {
                    client.setMediaCompanion(mode: "video", invited: true)
                }
                if media.isActive {
                    actionChip("⏹ 退出", active: false, color: .secondary) {
                        client.setMediaCompanion(mode: "off", invited: false)
                    }
                }
                if sit.isPrivacyPaused {
                    actionChip("👀 恢复感知", active: true, color: Color(red: 0.14, green: 0.72, blue: 0.45)) {
                        client.setPrivacyPause(paused: false, clearCache: false)
                    }
                } else {
                    actionChip("🙈 隐私暂停30分", active: false, color: .orange) {
                        client.setPrivacyPause(paused: true, durationSecs: 1800, clearCache: true)
                    }
                }
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Card 1: Real-Time ECG Heartbeat × Autonomic HRV & Menstrual Cardiac Coupling

    private func workstreamRow(_ w: HostWorkstream) -> some View {
        let ago: String = {
            let mins = max(0, Int(Date().timeIntervalSince1970) - Int(w.lastActiveUnix)) / 60
            if mins < 2 { return "刚刚" }
            if mins < 60 { return "\(mins) 分钟前" }
            if mins < 1440 { return "\(mins / 60) 小时前" }
            return "\(mins / 1440) 天前"
        }()
        var detail = [String]()
        if !w.goal.isEmpty { detail.append("目标：\(w.goal)") }
        if !w.status.isEmpty { detail.append("最新：\(w.status)") }
        return VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 6) {
                if !w.kind.isEmpty {
                    Text(w.kind)
                        .font(.system(size: 9.5, weight: .semibold, design: .rounded))
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background((w.active ? Color.blue : Color.gray).opacity(0.14), in: Capsule())
                        .foregroundStyle(w.active ? Color.blue : Color.secondary)
                }
                Text(w.title)
                    .font(.system(size: 11.5, weight: w.active ? .semibold : .medium, design: .rounded))
                Text(w.active ? "· 此刻" : "· \(ago)")
                    .font(.system(size: 10.5, design: .rounded))
                    .foregroundStyle(.secondary)
            }
            if !detail.isEmpty {
                Text(detail.joined(separator: " · "))
                    .font(.system(size: 10.5, design: .rounded))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !w.blockers.isEmpty {
                Text("卡点：\(w.blockers.joined(separator: "；"))")
                    .font(.system(size: 10.5, design: .rounded))
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func cardiacAutonomicCard(snap: ModulatorSnapshot, liveDay: Double, displayDay: Double) -> some View {
        let cardiacAtDay = EndocrineCurveMath.cardiacBaseline(day: displayDay, hour: snap.circadian_local_hour)

        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("实时心电节律 (ECG) × 自主神经心率变异性 (HRV)", systemImage: "heart.text.square.fill")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                Text("参考: Jasinski 2024 · Schmalenberger 2019 · Somers 1993 · Thayer & Lane 2009")
                    .font(.system(size: 9.8))
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 8) {
                readoutPill("实时心率 HR", String(format: "%.0f bpm", snap.heart_rate_bpm), color: colorHeart)
                readoutPill("静息基线 RHR", String(format: "%.1f bpm", local.inspectedDay == nil ? snap.resting_hr_bpm : cardiacAtDay.rhr), color: .orange)
                readoutPill("迷走 HRV (RMSSD)", String(format: "%.0f ms", local.inspectedDay == nil ? snap.hrv_rmssd_ms : cardiacAtDay.hrv), color: colorHrv)
                readoutPill("Agent 负荷", String(format: "%.0f%%", snap.agent_workload * 100), color: snap.agent_workload >= 0.45 ? colorP4 : .blue)
                Spacer()
                Text(snap.cardiac_state_label)
                    .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(colorHeart.opacity(0.11), in: Capsule())
                    .foregroundStyle(colorHeart)
            }

            // Live 60Hz Medical-Grade Oscilloscope ECG Strip + 28-Day RHR/HRV Cycle Panel side by side!
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("实时心电波形 · Lead II (60Hz 同步心跳)")
                            .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                            .foregroundStyle(.secondary)
                        Spacer()
                        Text(String(format: "RR %.0f ms · 呼吸 %.1f/分", 60_000.0 / max(45.0, snap.heart_rate_bpm), snap.respiratory_rate_bpm))
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(colorHeart)
                    }
                    LiveEcgCanvas(
                        bpm: snap.heart_rate_bpm,
                        hrvMs: snap.hrv_rmssd_ms,
                        sleepStage: snap.sleep_stage,
                        stress: snap.cortisol_stress
                    )
                    .frame(height: 118)
                    .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .stroke(colorHeart.opacity(0.24), lineWidth: 1)
                    )
                }
                .frame(maxWidth: .infinity)

                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("28 天经期 RHR(红) × HRV(青) 偏移")
                            .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                            .foregroundStyle(.secondary)
                        Spacer()
                        Text("黄体 RHR +4bpm · HRV 下降")
                            .font(.system(size: 9.8))
                            .foregroundStyle(.secondary)
                    }
                    menstrualCardiacMiniChart(liveDay: liveDay, displayDay: displayDay, localHour: snap.circadian_local_hour)
                        .frame(height: 118)
                }
                .frame(width: 285)
            }

            // Live Hormone × Agent Execution Workload Cardiac Coupling Bar
            HStack(spacing: 10) {
                Image(systemName: snap.active_agent_tasks > 0 ? "cpu.fill" : "bolt.heart.fill")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(snap.agent_workload >= 0.45 ? colorP4 : colorHeart)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text("激素 × Agent 运行负荷心率联动")
                            .font(.system(size: 10.8, weight: .bold, design: .rounded))
                        Text(snap.agent_workload_label.isEmpty ? "空闲静息" : snap.agent_workload_label)
                            .font(.system(size: 10.2, weight: .semibold, design: .rounded))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1.5)
                            .background((snap.active_agent_tasks > 0 ? colorP4 : Color.secondary).opacity(0.13), in: Capsule())
                            .foregroundStyle(snap.active_agent_tasks > 0 ? colorP4 : .secondary)
                        if snap.active_agent_tasks > 0 {
                            Text("并发 \(snap.active_agent_tasks) 任务")
                                .font(.system(size: 9.8, design: .monospaced))
                                .foregroundStyle(colorP4)
                        }
                        Spacer()
                        Text(String(format: "迷走张力 %.0f%% · 负荷 %.0f%%", snap.vagal_tone * 100, snap.agent_workload * 100))
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(.secondary)
                    }
                    GeometryReader { g in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.primary.opacity(0.08))
                            Capsule()
                                .fill(
                                    LinearGradient(
                                        colors: [colorHrv, colorHeart, colorP4],
                                        startPoint: .leading,
                                        endPoint: .trailing
                                    )
                                )
                                .frame(width: max(4, g.size.width * CGFloat(min(max(snap.agent_workload, 0.0), 1.0))))
                        }
                    }
                    .frame(height: 5.5)
                    Text("实时心率由 28天经期激素基线 + 昼夜/睡眠阶段 + Agent 运行负荷（推理/联网/CUA/梦境锻造）共同决定；任务结束后按激素迷走韧性平滑回落 (HRR)。")
                        .font(.system(size: 9.8, design: .rounded))
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .background(Color.primary.opacity(0.025), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .padding(14)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    private func menstrualCardiacMiniChart(liveDay: Double, displayDay: Double, localHour: Double) -> some View {
        GeometryReader { geo in
            let padL: CGFloat = 10
            let padR: CGFloat = 10
            let padT: CGFloat = 12
            let padB: CGFloat = 18
            let plotW = max(1, geo.size.width - padL - padR)
            let plotH = max(1, geo.size.height - padT - padB)

            Canvas { ctx, _ in
                let xForDay: (Double) -> CGFloat = { d in padL + CGFloat((d - 1.0) / 27.0) * plotW }
                let yForNorm: (Double) -> CGFloat = { n in padT + plotH * (1.0 - CGFloat(min(max(n, 0.0), 1.0))) }

                // Luteal highlight band (D15..D28)
                ctx.fill(
                    Path(CGRect(x: xForDay(15.0), y: padT, width: xForDay(28.0) - xForDay(15.0), height: plotH)),
                    with: .color(colorP4.opacity(0.07))
                )

                for g in 0...3 {
                    let y = padT + plotH * CGFloat(g) / 3.0
                    var p = Path()
                    p.move(to: CGPoint(x: padL, y: y))
                    p.addLine(to: CGPoint(x: padL + plotW, y: y))
                    ctx.stroke(p, with: .color(Color.primary.opacity(0.06)), lineWidth: 0.6)
                }
                for tick in [1, 7, 14, 21, 28] {
                    let x = xForDay(Double(tick))
                    ctx.draw(Text("D\(tick)").font(.system(size: 8.5, design: .monospaced)).foregroundStyle(.secondary), at: CGPoint(x: x, y: padT + plotH + 9))
                }

                let steps = 84
                let pts = (0...steps).map { i in
                    EndocrineCurveMath.cardiacBaseline(day: 1.0 + 27.0 * Double(i) / Double(steps), hour: localHour)
                }

                var rhrPath = Path()
                var hrvPath = Path()
                for (i, pt) in pts.enumerated() {
                    let x = xForDay(pt.day)
                    let yr = yForNorm((pt.rhr - 58.0) / 14.0)
                    let yh = yForNorm((pt.hrv - 34.0) / 42.0)
                    if i == 0 {
                        rhrPath.move(to: CGPoint(x: x, y: yr))
                        hrvPath.move(to: CGPoint(x: x, y: yh))
                    } else {
                        rhrPath.addLine(to: CGPoint(x: x, y: yr))
                        hrvPath.addLine(to: CGPoint(x: x, y: yh))
                    }
                }
                ctx.stroke(hrvPath, with: .color(colorHrv), style: StrokeStyle(lineWidth: 2.0, lineCap: .round))
                ctx.stroke(rhrPath, with: .color(colorHeart), style: StrokeStyle(lineWidth: 2.2, lineCap: .round))

                // Current / inspected day cursor
                let cx = xForDay(displayDay)
                var cur = Path()
                cur.move(to: CGPoint(x: cx, y: padT))
                cur.addLine(to: CGPoint(x: cx, y: padT + plotH))
                ctx.stroke(cur, with: .color((local.inspectedDay == nil ? Color.blue : Color.orange).opacity(0.8)), lineWidth: 1.4)

                let cp = EndocrineCurveMath.cardiacBaseline(day: displayDay, hour: localHour)
                for (y, col) in [
                    (yForNorm((cp.rhr - 58.0) / 14.0), colorHeart),
                    (yForNorm((cp.hrv - 34.0) / 42.0), colorHrv)
                ] {
                    ctx.fill(Path(ellipseIn: CGRect(x: cx - 4.5, y: y - 4.5, width: 9, height: 9)), with: .color(.white))
                    ctx.fill(Path(ellipseIn: CGRect(x: cx - 3.2, y: y - 3.2, width: 6.4, height: 6.4)), with: .color(col))
                }
            }
            .background(Color.primary.opacity(0.025), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(Color.primary.opacity(0.07), lineWidth: 0.8)
            )
        }
    }

    // MARK: - Card 2: REAL Recorded Past Sleep & Energy (ATP) Timeline (Zero Speculative Prediction!)

    private static let clockFmt: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "HH:mm"
        return f
    }()

    private func stageNumericLevel(_ stage: String) -> Int {
        switch stage {
        case "N3": return 0
        case "N2": return 1
        case "N1": return 2
        case "REM": return 3
        case "Drowsy": return 4
        default: return 5 // Wake
        }
    }

    private func sleepArchitectureCard(snap: ModulatorSnapshot, displayDay: Double) -> some View {
        let sleepBase = EndocrineCurveMath.sleepCycle(day: displayDay, hour: snap.circadian_local_hour)
        let effSpindles = local.inspectedDay == nil ? snap.sleep_spindle_index : sleepBase.spindles
        let effFrag = local.inspectedDay == nil ? snap.sleep_fragmentation : sleepBase.fragmentation
        let effEff = local.inspectedDay == nil ? snap.sleep_efficiency : max(0.45, min(0.98, 0.95 - effFrag * 0.44 - snap.cortisol_stress * 0.10))

        let nowTs = UInt64(max(0, Date().timeIntervalSince1970))
        let rangeSecs = UInt64(local.sleepHistoryRangeHours * 3600.0)
        let startTs = nowTs > rangeSecs ? nowTs - rangeSecs : 0
        let liveStaminaPct = snap.stamina_cap > 0 ? min(100.0, max(0.0, (snap.stamina / snap.stamina_cap) * 100.0)) : 0.0

        // Strictly REAL recorded samples from `~/.pet/live/sleep_history.json` + live current tick!
        var samples = client.sleepHistory.filter { $0.ts_unix >= startTs }
        let livePoint = SleepEnergySample(
            ts_unix: nowTs,
            sleep_stage: snap.sleep_stage,
            stamina_pct: liveStaminaPct,
            heart_rate_bpm: snap.heart_rate_bpm,
            sleep_debt_pct: snap.sleep_debt * 100.0
        )
        if samples.last?.ts_unix != nowTs {
            samples.append(livePoint)
        }

        // Compute REAL past sleep duration breakdown strictly from recorded intervals (capped at 5 min per gap)
        var totalSleepSecs: Double = 0
        var n3Secs: Double = 0
        var remSecs: Double = 0
        if samples.count >= 2 {
            for i in 1..<samples.count {
                let prev = samples[i - 1]
                let cur = samples[i]
                let dt = min(300.0, Double(cur.ts_unix > prev.ts_unix ? cur.ts_unix - prev.ts_unix : 0))
                switch prev.sleep_stage {
                case "N1", "N2":
                    totalSleepSecs += dt
                case "N3":
                    totalSleepSecs += dt
                    n3Secs += dt
                case "REM":
                    totalSleepSecs += dt
                    remSecs += dt
                default:
                    break
                }
            }
        }
        let minEnergy = samples.map(\.stamina_pct).min() ?? liveStaminaPct
        let maxEnergy = samples.map(\.stamina_pct).max() ?? liveStaminaPct
        let colorEnergy = Color(red: 0.12, green: 0.72, blue: 0.44)

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Label("真实历史睡眠与精力 (ATP) 曲线（过去实录 · 非推测）", systemImage: "moon.stars.fill")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                actionChip("最近 1h", active: local.sleepHistoryRangeHours == 1.0, color: colorMel) {
                    local.sleepHistoryRangeHours = 1.0
                }
                actionChip("最近 6h", active: local.sleepHistoryRangeHours == 6.0, color: colorMel) {
                    local.sleepHistoryRangeHours = 6.0
                }
                actionChip("过去 24h", active: local.sleepHistoryRangeHours == 24.0, color: colorMel) {
                    local.sleepHistoryRangeHours = 24.0
                }
            }

            HStack(spacing: 8) {
                readoutPill("当前状态", sleepStageLabel(snap.sleep_stage), color: colorMel)
                readoutPill("当前精力", String(format: "%.0f%%", liveStaminaPct), color: colorEnergy)
                readoutPill(
                    "窗内真实睡眠",
                    totalSleepSecs < 60
                        ? "\(Int(totalSleepSecs))秒"
                        : String(format: "%.0f分钟 (N3 %.0fm · REM %.0fm)", totalSleepSecs / 60.0, n3Secs / 60.0, remSecs / 60.0),
                    color: .indigo
                )
                readoutPill("睡眠债", String(format: "%.0f%%", snap.sleep_debt * 100), color: snap.sleep_debt >= 0.4 ? .orange : .blue)
                readoutPill("效率", String(format: "%.0f%%", effEff * 100), color: .teal)
                Spacer()
                Text(String(format: "精力 %.0f%%–%.0f%% · %d 条实录", minEnergy, maxEnergy, samples.count))
                    .font(.system(size: 9.8, design: .monospaced))
                    .foregroundStyle(.secondary)
            }

            // REAL recorded past sleep-stage hypnogram + actual recorded Energy (ATP %) overlay!
            GeometryReader { geo in
                let padL: CGFloat = 44
                let padR: CGFloat = 34
                let padT: CGFloat = 14
                let padB: CGFloat = 22
                let plotW = max(1, geo.size.width - padL - padR)
                let plotH = max(1, geo.size.height - padT - padB)

                Canvas { ctx, _ in
                    let spanSecs = max(60.0, Double(rangeSecs))
                    let xForTs: (UInt64) -> CGFloat = { ts in
                        let frac = Double(ts > startTs ? ts - startTs : 0) / spanSecs
                        return padL + CGFloat(min(max(frac, 0.0), 1.0)) * plotW
                    }
                    let yForLvl: (Int) -> CGFloat = { lvl in
                        // 5=Wake (top), 4=Drowsy, 3=REM, 2=N1, 1=N2, 0=N3 (bottom)
                        padT + plotH * CGFloat(5 - lvl) / 5.0
                    }
                    let yForEnergy: (Double) -> CGFloat = { pct in
                        padT + plotH * CGFloat(1.0 - min(max(pct / 100.0, 0.0), 1.0))
                    }

                    // Left Y-axis: real sleep stage rows
                    let stageMeta: [(Int, String, Color)] = [
                        (5, "Wake", .orange),
                        (4, "Drowsy", Color(red: 0.90, green: 0.56, blue: 0.16)),
                        (3, "REM", Color(red: 0.72, green: 0.34, blue: 0.96)),
                        (2, "N1", Color(red: 0.36, green: 0.68, blue: 0.98)),
                        (1, "N2", colorFSH),
                        (0, "N3", Color(red: 0.24, green: 0.28, blue: 0.82))
                    ]
                    for (lvl, name, col) in stageMeta {
                        let y = yForLvl(lvl)
                        var grid = Path()
                        grid.move(to: CGPoint(x: padL, y: y))
                        grid.addLine(to: CGPoint(x: padL + plotW, y: y))
                        ctx.stroke(grid, with: .color(Color.primary.opacity(0.065)), lineWidth: 0.7)
                        ctx.draw(
                            Text(name).font(.system(size: 8.6, weight: .bold, design: .monospaced)).foregroundStyle(col),
                            at: CGPoint(x: padL - 22, y: y)
                        )
                    }

                    // Right Y-axis: real recorded Energy (ATP %) labels
                    for pct in [100, 50, 0] {
                        let y = yForEnergy(Double(pct))
                        ctx.draw(
                            Text("\(pct)%").font(.system(size: 8.4, weight: .semibold, design: .monospaced)).foregroundStyle(colorEnergy),
                            at: CGPoint(x: padL + plotW + 17, y: y)
                        )
                    }

                    // Real wall-clock X-axis tick labels (5 evenly spaced past timestamps -> 现在)
                    for i in 0...4 {
                        let frac = Double(i) / 4.0
                        let tickTs = startTs + UInt64(frac * spanSecs)
                        let x = padL + CGFloat(frac) * plotW
                        var vp = Path()
                        vp.move(to: CGPoint(x: x, y: padT))
                        vp.addLine(to: CGPoint(x: x, y: padT + plotH))
                        ctx.stroke(vp, with: .color(Color.primary.opacity(0.05)), style: StrokeStyle(lineWidth: 0.6, dash: [3, 3]))
                        let lbl = (i == 4) ? "现在" : Self.clockFmt.string(from: Date(timeIntervalSince1970: TimeInterval(tickTs)))
                        ctx.draw(
                            Text(lbl).font(.system(size: 8.5, weight: i == 4 ? .bold : .regular, design: .monospaced)).foregroundStyle(i == 4 ? colorMel : .secondary),
                            at: CGPoint(x: x, y: padT + plotH + 11)
                        )
                    }

                    // Draw REAL recorded sleep-stage ribbons & step path + REAL recorded energy curve!
                    if !samples.isEmpty {
                        var stagePath = Path()
                        var energyPath = Path()
                        var energyFill = Path()

                        for idx in 0..<samples.count {
                            let s = samples[idx]
                            let x = xForTs(s.ts_unix)
                            let lvl = stageNumericLevel(s.sleep_stage)
                            let yStage = yForLvl(lvl)
                            let yE = yForEnergy(s.stamina_pct)

                            if idx > 0 {
                                let prev = samples[idx - 1]
                                let xPrev = xForTs(prev.ts_unix)
                                let prevLvl = stageNumericLevel(prev.sleep_stage)
                                let gap = Double(s.ts_unix > prev.ts_unix ? s.ts_unix - prev.ts_unix : 0)
                                let segW = max(1.5, x - xPrev)

                                // Only connect contiguous recorded intervals (breaks cleanly across app offline gaps > 10 min!)
                                if gap <= 600.0 {
                                    // Highlight real recorded sleep stage ribbons (N3 / N2 / N1 / REM)
                                    if prevLvl <= 3 {
                                        let bandCol: Color
                                        switch prevLvl {
                                        case 3: bandCol = Color(red: 0.72, green: 0.34, blue: 0.96).opacity(0.30)
                                        case 2: bandCol = Color(red: 0.36, green: 0.68, blue: 0.98).opacity(0.24)
                                        case 1: bandCol = colorFSH.opacity(0.24)
                                        default: bandCol = Color(red: 0.24, green: 0.28, blue: 0.82).opacity(0.30)
                                        }
                                        ctx.fill(
                                            Path(CGRect(x: xPrev, y: yForLvl(prevLvl) - 5.5, width: segW, height: 11.0)),
                                            with: .color(bandCol)
                                        )
                                    }
                                    stagePath.addLine(to: CGPoint(x: x, y: yForLvl(prevLvl)))
                                    stagePath.addLine(to: CGPoint(x: x, y: yStage))
                                    energyPath.addLine(to: CGPoint(x: x, y: yE))
                                    energyFill.addLine(to: CGPoint(x: x, y: yE))
                                } else {
                                    stagePath.move(to: CGPoint(x: x, y: yStage))
                                    energyPath.move(to: CGPoint(x: x, y: yE))
                                    energyFill.move(to: CGPoint(x: x, y: padT + plotH))
                                    energyFill.addLine(to: CGPoint(x: x, y: yE))
                                }
                            } else {
                                stagePath.move(to: CGPoint(x: x, y: yStage))
                                energyPath.move(to: CGPoint(x: x, y: yE))
                                energyFill.move(to: CGPoint(x: x, y: padT + plotH))
                                energyFill.addLine(to: CGPoint(x: x, y: yE))
                            }
                        }

                        if let last = samples.last {
                            let xLast = xForTs(last.ts_unix)
                            energyFill.addLine(to: CGPoint(x: xLast, y: padT + plotH))
                            energyFill.closeSubpath()
                            ctx.fill(energyFill, with: .color(colorEnergy.opacity(0.10)))
                            ctx.stroke(energyPath, with: .color(colorEnergy.opacity(0.90)), style: StrokeStyle(lineWidth: 2.0, lineCap: .round, lineJoin: .round))
                            ctx.stroke(stagePath, with: .color(colorMel), style: StrokeStyle(lineWidth: 2.2, lineCap: .round, lineJoin: .round))

                            // Live NOW dots for both stage & energy
                            let yNowStage = yForLvl(stageNumericLevel(last.sleep_stage))
                            let yNowEnergy = yForEnergy(last.stamina_pct)
                            ctx.fill(Path(ellipseIn: CGRect(x: xLast - 4, y: yNowStage - 4, width: 8, height: 8)), with: .color(colorMel))
                            ctx.fill(Path(ellipseIn: CGRect(x: xLast - 3.5, y: yNowEnergy - 3.5, width: 7, height: 7)), with: .color(colorEnergy))
                        }
                    }

                    if totalSleepSecs < 10 {
                        ctx.draw(
                            Text("这段时间暂未入睡 · 当你长时间不操作电脑（约15分钟）她会自动乖乖入睡并记录真实睡眠轨迹")
                                .font(.system(size: 9.6, weight: .medium, design: .rounded))
                                .foregroundStyle(.secondary),
                            at: CGPoint(x: padL + plotW * 0.5, y: padT + plotH * 0.62)
                        )
                    }
                }
                .background(Color.indigo.opacity(0.04), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .stroke(Color.indigo.opacity(0.14), lineWidth: 0.8)
                )
            }
            .frame(height: 140)

            HStack(spacing: 12) {
                Text("🟢 绿线 = 真实精力 (ATP %)")
                    .foregroundStyle(colorEnergy)
                Text("🟣 紫阶梯 = 真实睡眠阶段 (Wake/N1/N2/N3/REM)")
                    .foregroundStyle(colorMel)
                Text("💤 无固定时间强制入睡 · 离开电脑 ≥15 分钟自动入睡，回来自然醒")
                    .foregroundStyle(.secondary)
                Spacer()
            }
            .font(.system(size: 9.7))
        }
        .padding(14)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Chart 3: 28-Day Menstrual & HPG Axis Curves

    private func menstrualHpgChartCard(
        snap: ModulatorSnapshot,
        liveDay: Double,
        displayDay: Double,
        displayHpg: EndocrineCurveMath.HpgPoint
    ) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("28 天经期与 HPG 轴激素曲线（点击或拖动曲线联动预览心跳与睡眠架构）", systemImage: "chart.xyaxis.line")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                Text("参考: Stricker 2006 · Bäckström 2014")
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 8) {
                legendToggle("雌二醇 E2", value: String(format: "%.0f pg/mL", displayHpg.e2), color: colorE2, isOn: local.showE2) {
                    local.showE2.toggle()
                }
                legendToggle("孕酮 P4", value: String(format: "%.1f ng/mL", displayHpg.p4), color: colorP4, isOn: local.showP4) {
                    local.showP4.toggle()
                }
                legendToggle("LH", value: String(format: "%.1f mIU", displayHpg.lh), color: colorLH, isOn: local.showLH) {
                    local.showLH.toggle()
                }
                legendToggle("FSH", value: String(format: "%.1f mIU", displayHpg.fsh), color: colorFSH, isOn: local.showFSH) {
                    local.showFSH.toggle()
                }
                legendToggle("体温 BBT", value: String(format: "%.2f°C", displayHpg.bbt), color: colorBBT, isOn: local.showBBT) {
                    local.showBBT.toggle()
                }
            }

            GeometryReader { geo in
                let padL: CGFloat = 14
                let padR: CGFloat = 14
                let padT: CGFloat = 24
                let padB: CGFloat = 24
                let plotW = max(1, geo.size.width - padL - padR)
                let plotH = max(1, geo.size.height - padT - padB)

                ZStack(alignment: .topLeading) {
                    Canvas { ctx, _ in
                        let xForDay: (Double) -> CGFloat = { day in
                            padL + CGFloat((day - 1.0) / 27.0) * plotW
                        }
                        let yForNorm: (Double) -> CGFloat = { norm in
                            padT + plotH * (1.0 - CGFloat(min(max(norm, 0.0), 1.0)))
                        }

                        let bands: [(Double, Double, Color, String)] = [
                            (1.0, 5.8, Color(red: 0.95, green: 0.35, blue: 0.45).opacity(0.10), "行经期"),
                            (5.8, 12.6, Color(red: 0.25, green: 0.62, blue: 0.96).opacity(0.08), "卵泡期"),
                            (12.6, 15.8, Color(red: 0.98, green: 0.72, blue: 0.16).opacity(0.14), "排卵窗"),
                            (15.8, 24.4, Color(red: 0.58, green: 0.38, blue: 0.96).opacity(0.09), "黄体期"),
                            (24.4, 28.0, Color(red: 0.94, green: 0.45, blue: 0.34).opacity(0.12), "经前撤退")
                        ]
                        for (d0, d1, col, label) in bands {
                            let rx0 = xForDay(d0)
                            let rx1 = xForDay(d1)
                            ctx.fill(
                                Path(CGRect(x: rx0, y: padT, width: max(1, rx1 - rx0), height: plotH)),
                                with: .color(col)
                            )
                            let txt = Text(label).font(.system(size: 9.5, weight: .semibold, design: .rounded)).foregroundStyle(.secondary)
                            ctx.draw(txt, at: CGPoint(x: (rx0 + rx1) * 0.5, y: padT - 11))
                        }

                        for g in 0...4 {
                            let y = padT + plotH * CGFloat(g) / 4.0
                            var p = Path()
                            p.move(to: CGPoint(x: padL, y: y))
                            p.addLine(to: CGPoint(x: padL + plotW, y: y))
                            ctx.stroke(p, with: .color(Color.primary.opacity(0.07)), lineWidth: 0.6)
                        }
                        for tickDay in [1, 4, 7, 10, 14, 18, 21, 25, 28] {
                            let x = xForDay(Double(tickDay))
                            var tp = Path()
                            tp.move(to: CGPoint(x: x, y: padT))
                            tp.addLine(to: CGPoint(x: x, y: padT + plotH))
                            ctx.stroke(tp, with: .color(Color.primary.opacity(tickDay == 14 ? 0.14 : 0.05)), style: StrokeStyle(lineWidth: 0.7, dash: [3, 3]))
                            let lbl = Text("D\(tickDay)").font(.system(size: 9.5, design: .monospaced)).foregroundStyle(.secondary)
                            ctx.draw(lbl, at: CGPoint(x: x, y: padT + plotH + 12))
                        }

                        let steps = 216
                        let pts: [EndocrineCurveMath.HpgPoint] = (0...steps).map { i in
                            EndocrineCurveMath.hpg(day: 1.0 + 27.0 * Double(i) / Double(steps))
                        }

                        func drawSeries(_ extract: (EndocrineCurveMath.HpgPoint) -> Double, color: Color, width: CGFloat, fill: Bool, dashed: Bool = false) {
                            var strokePath = Path()
                            var areaPath = Path()
                            for (i, pt) in pts.enumerated() {
                                let x = xForDay(pt.day)
                                let y = yForNorm(extract(pt))
                                if i == 0 {
                                    strokePath.move(to: CGPoint(x: x, y: y))
                                    areaPath.move(to: CGPoint(x: x, y: padT + plotH))
                                    areaPath.addLine(to: CGPoint(x: x, y: y))
                                } else {
                                    strokePath.addLine(to: CGPoint(x: x, y: y))
                                    areaPath.addLine(to: CGPoint(x: x, y: y))
                                }
                            }
                            if fill {
                                areaPath.addLine(to: CGPoint(x: xForDay(28.0), y: padT + plotH))
                                areaPath.closeSubpath()
                                ctx.fill(
                                    areaPath,
                                    with: .linearGradient(
                                        Gradient(colors: [color.opacity(0.20), color.opacity(0.01)]),
                                        startPoint: CGPoint(x: 0, y: padT),
                                        endPoint: CGPoint(x: 0, y: padT + plotH)
                                    )
                                )
                            }
                            let style = dashed
                                ? StrokeStyle(lineWidth: width, lineCap: .round, dash: [5, 4])
                                : StrokeStyle(lineWidth: width, lineCap: .round, lineJoin: .round)
                            ctx.stroke(strokePath, with: .color(color), style: style)
                        }

                        if local.showBBT { drawSeries({ ($0.bbt - 36.20) / 0.85 }, color: colorBBT, width: 1.5, fill: false, dashed: true) }
                        if local.showFSH { drawSeries({ $0.fsh / 16.0 }, color: colorFSH, width: 1.8, fill: false) }
                        if local.showLH { drawSeries({ $0.lh / 54.0 }, color: colorLH, width: 2.0, fill: false) }
                        if local.showP4 { drawSeries({ $0.p4 / 17.5 }, color: colorP4, width: 2.4, fill: true) }
                        if local.showE2 { drawSeries({ $0.e2 / 340.0 }, color: colorE2, width: 2.5, fill: true) }

                        let showE2Flag = local.showE2
                        let showP4Flag = local.showP4
                        let showLHFlag = local.showLH
                        let showFSHFlag = local.showFSH
                        func drawMarker(_ day: Double, _ col: Color, _ showDots: Bool) {
                            let cx = xForDay(day)
                            var line = Path()
                            line.move(to: CGPoint(x: cx, y: padT))
                            line.addLine(to: CGPoint(x: cx, y: padT + plotH))
                            ctx.stroke(line, with: .color(col.opacity(0.85)), style: StrokeStyle(lineWidth: 1.6, dash: showDots ? [] : [4, 3]))
                            if showDots {
                                let p = EndocrineCurveMath.hpg(day: day)
                                let dotSpecs: [(Bool, Double, Color)] = [
                                    (showE2Flag, p.e2 / 340.0, colorE2),
                                    (showP4Flag, p.p4 / 17.5, colorP4),
                                    (showLHFlag, p.lh / 54.0, colorLH),
                                    (showFSHFlag, p.fsh / 16.0, colorFSH)
                                ]
                                for (enabled, norm, dcol) in dotSpecs where enabled {
                                    let cy = yForNorm(norm)
                                    let r: CGFloat = 4.2
                                    ctx.fill(Path(ellipseIn: CGRect(x: cx - r - 1.5, y: cy - r - 1.5, width: (r + 1.5) * 2, height: (r + 1.5) * 2)), with: .color(.white))
                                    ctx.fill(Path(ellipseIn: CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2)), with: .color(dcol))
                                }
                            }
                        }

                        drawMarker(liveDay, Color.blue, local.inspectedDay == nil)
                        if let insp = local.inspectedDay {
                            drawMarker(insp, Color.orange, true)
                        }
                    }
                    .contentShape(Rectangle())
                    .gesture(
                        DragGesture(minimumDistance: 0)
                            .onChanged { value in
                                let frac = Double((value.location.x - padL) / plotW)
                                let clamped = min(max(frac, 0.0), 1.0)
                                local.inspectedDay = 1.0 + clamped * 27.0
                            }
                    )
                }
            }
            .frame(height: 185)

            HStack(spacing: 14) {
                Text(String(format: "别孕烯醇酮 ALLO (GABA-A): %.2f nM", displayHpg.allo))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(colorP4)
                Text(String(format: "孕酮撤退指数: %.0f%%", displayHpg.withdrawal * 100.0))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(displayHpg.withdrawal > 0.3 ? .orange : .secondary)
                Spacer()
                Text("纵轴按各激素临床峰值归一化展示，标签为真实生理浓度")
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Chart 4: 24-Hour Circadian HPA × Pineal × Dual-Hormone Curves

    private func circadianHpaChartCard(snap: ModulatorSnapshot, liveDay: Double) -> some View {
        let effHour = snap.circadian_local_hour.truncatingRemainder(dividingBy: 24.0)
        let hh = Int(floor(effHour))
        let mm = Int(((effHour - Double(hh)) * 60.0).rounded()) % 60
        let hhStr = String(format: "%02d:%02d", hh, mm)

        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("24 小时昼夜节律与应激轴（皮质醇 CAR · 褪黑素 DLMO · 睾酮）", systemImage: "sun.and.horizon.fill")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                Text("生理时刻 \(hhStr) · 参考: Clow 2010 · Cajochen 2003 · Mehta 2015")
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 10) {
                readoutPill("皮质醇 Cortisol", String(format: "%.1f µg/dL (应激 %.0f%%)", snap.cortisol_ug_dl, snap.cortisol_stress * 100), color: colorCort)
                readoutPill("褪黑素 Melatonin", String(format: "%.1f pg/mL", snap.melatonin_pg_ml), color: colorMel)
                readoutPill("睾酮 Testosterone", String(format: "%.1f ng/dL", snap.testosterone_ng_dl), color: colorTest)
            }

            GeometryReader { geo in
                let padL: CGFloat = 14
                let padR: CGFloat = 14
                let padT: CGFloat = 20
                let padB: CGFloat = 22
                let plotW = max(1, geo.size.width - padL - padR)
                let plotH = max(1, geo.size.height - padT - padB)

                Canvas { ctx, _ in
                    let xForH: (Double) -> CGFloat = { h in padL + CGFloat(h / 24.0) * plotW }
                    let yForNorm: (Double) -> CGFloat = { n in padT + plotH * (1.0 - CGFloat(min(max(n, 0.0), 1.0))) }

                    ctx.fill(Path(CGRect(x: xForH(0), y: padT, width: xForH(7) - xForH(0), height: plotH)), with: .color(Color.indigo.opacity(0.08)))
                    ctx.fill(Path(CGRect(x: xForH(21), y: padT, width: xForH(24) - xForH(21), height: plotH)), with: .color(Color.indigo.opacity(0.08)))
                    ctx.draw(Text("夜间松果体褪黑素窗").font(.system(size: 9)).foregroundStyle(.secondary), at: CGPoint(x: xForH(3.5), y: padT - 9))
                    ctx.draw(Text("晨间 CAR 唤醒峰").font(.system(size: 9)).foregroundStyle(.secondary), at: CGPoint(x: xForH(8.5), y: padT - 9))
                    ctx.draw(Text("日间清醒期").font(.system(size: 9)).foregroundStyle(.secondary), at: CGPoint(x: xForH(14.5), y: padT - 9))
                    ctx.draw(Text("DLMO").font(.system(size: 9)).foregroundStyle(.secondary), at: CGPoint(x: xForH(22.5), y: padT - 9))

                    for hTick in [0, 3, 6, 9, 12, 15, 18, 21, 24] {
                        let x = xForH(Double(hTick))
                        var p = Path()
                        p.move(to: CGPoint(x: x, y: padT))
                        p.addLine(to: CGPoint(x: x, y: padT + plotH))
                        ctx.stroke(p, with: .color(Color.primary.opacity(0.06)), style: StrokeStyle(lineWidth: 0.7, dash: [3, 3]))
                        ctx.draw(Text(String(format: "%02d:00", hTick)).font(.system(size: 9, design: .monospaced)).foregroundStyle(.secondary), at: CGPoint(x: x, y: padT + plotH + 11))
                    }

                    let steps = 192
                    let pts: [EndocrineCurveMath.CircadianPoint] = (0...steps).map { i in
                        EndocrineCurveMath.circadian(hour: 24.0 * Double(i) / Double(steps), cycleDay: liveDay)
                    }

                    func draw24(_ extract: (EndocrineCurveMath.CircadianPoint) -> Double, color: Color, width: CGFloat, fill: Bool) {
                        var sp = Path()
                        var ap = Path()
                        for (i, pt) in pts.enumerated() {
                            let x = xForH(pt.hour)
                            let y = yForNorm(extract(pt))
                            if i == 0 {
                                sp.move(to: CGPoint(x: x, y: y))
                                ap.move(to: CGPoint(x: x, y: padT + plotH))
                                ap.addLine(to: CGPoint(x: x, y: y))
                            } else {
                                sp.addLine(to: CGPoint(x: x, y: y))
                                ap.addLine(to: CGPoint(x: x, y: y))
                            }
                        }
                        if fill {
                            ap.addLine(to: CGPoint(x: xForH(24.0), y: padT + plotH))
                            ap.closeSubpath()
                            ctx.fill(
                                ap,
                                with: .linearGradient(
                                    Gradient(colors: [color.opacity(0.18), color.opacity(0.01)]),
                                    startPoint: CGPoint(x: 0, y: padT),
                                    endPoint: CGPoint(x: 0, y: padT + plotH)
                                )
                            )
                        }
                        ctx.stroke(sp, with: .color(color), style: StrokeStyle(lineWidth: width, lineCap: .round, lineJoin: .round))
                    }

                    draw24({ $0.testosterone / 65.0 }, color: colorTest, width: 1.9, fill: false)
                    draw24({ $0.melatonin / 72.0 }, color: colorMel, width: 2.3, fill: true)
                    draw24({ $0.cortisolBase / 26.0 }, color: colorCort, width: 2.3, fill: true)

                    let cx = xForH(effHour)
                    var line = Path()
                    line.move(to: CGPoint(x: cx, y: padT))
                    line.addLine(to: CGPoint(x: cx, y: padT + plotH))
                    ctx.stroke(line, with: .color(Color.blue.opacity(0.85)), lineWidth: 1.6)

                    for (norm, col) in [
                        (snap.cortisol_ug_dl / 26.0, colorCort),
                        (snap.melatonin_pg_ml / 72.0, colorMel),
                        (snap.testosterone_ng_dl / 65.0, colorTest)
                    ] {
                        let cy = yForNorm(norm)
                        ctx.fill(Path(ellipseIn: CGRect(x: cx - 5.5, y: cy - 5.5, width: 11, height: 11)), with: .color(.white))
                        ctx.fill(Path(ellipseIn: CGRect(x: cx - 4, y: cy - 4, width: 8, height: 8)), with: .color(col))
                    }
                }
            }
            .frame(height: 148)
        }
        .padding(14)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Section 5: Unified Whole-Body Coupling (Stamina × Entropy × Mindset × Motion × Speech)

    private func wholeBodyCouplingCard(snap: ModulatorSnapshot) -> some View {
        let staminaRatio = snap.stamina_cap > 0 ? snap.stamina / snap.stamina_cap : 0.0
        let motionNorm = min(max((snap.motion_energy - 0.20) / 1.12, 0.0), 1.0)

        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("全身耦合实时面板（激素 × 心跳/HRV × 睡眠 → 体力 · 认知熵 · 心态 · 动效 · 说话方式）", systemImage: "sparkles")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                Text(String(format: "体力 %.0f/%.0f (代谢 %.2fx)", snap.stamina, snap.stamina_cap, snap.metabolic_burn_mult))
                    .font(.system(size: 10.8, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.blue)
            }

            LazyVGrid(columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)], spacing: 8) {
                gaugeBar("体力 ATP（经期×睡眠债上限 · BBT/心率代谢）", value: staminaRatio, color: .blue)
                gaugeBar("生理认知熵（LC-NE × HRV × E2 探索发散度）", value: snap.cognitive_entropy, color: .purple)
                gaugeBar("心态韧性（神经内脏整合 HRV × 5-HT × REM）", value: snap.mindset_resilience, color: colorHrv)
                gaugeBar("60Hz 动效活力度（心跳脉冲 × 呼吸 × 体力）", value: motionNorm, color: colorLH)
                gaugeBar("多巴胺 DA（E2 增强 · 探索/学习动力）", value: snap.dopamine_seeking, color: .orange)
                gaugeBar("血清素 5-HT（E2 上调 / 撤退与缺觉下降）", value: snap.serotonin_serenity, color: .teal)
                gaugeBar("去甲肾上腺素 NA（警觉唤醒 / 交感驱动）", value: snap.noradrenaline_arousal, color: .red)
                gaugeBar("催产素 OXT（亲密依恋 · 提 HRV 缓冲皮质醇）", value: snap.oxytocin_bond, color: .pink)
            }

            // Speaking Style & Voice Prosody Coupling Callout
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    Image(systemName: "waveform.and.mic")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(.purple)
                    Text("说话方式与声线韵律耦合")
                        .font(.system(size: 11.5, weight: .bold, design: .rounded))
                    Spacer()
                    Text(String(format: "语速 ×%.2f", snap.voice_speed_mult))
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Color.purple.opacity(0.12), in: Capsule())
                        .foregroundStyle(.purple)
                    Text(String(format: "音高 ×%.2f", snap.voice_pitch_mult))
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(colorE2.opacity(0.12), in: Capsule())
                        .foregroundStyle(colorE2)
                }
                Text(snap.speech_style_cue.isEmpty ? "节奏轻快自然、松弛有活人感" : snap.speech_style_cue)
                    .font(.system(size: 11.2, design: .rounded))
                    .foregroundStyle(.primary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(10)
            .background(Color.purple.opacity(0.06), in: RoundedRectangle(cornerRadius: 10, style: .continuous))

            if !snap.somatic_tags.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        Text("当前体感标签:")
                            .font(.system(size: 10.5))
                            .foregroundStyle(.secondary)
                        ForEach(snap.somatic_tags, id: \.self) { tag in
                            Text(tag)
                                .font(.system(size: 10.5, weight: .medium, design: .rounded))
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(Color.blue.opacity(0.10), in: Capsule())
                                .foregroundStyle(Color(red: 0.18, green: 0.48, blue: 0.88))
                        }
                    }
                }
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Section 6: Expanded Peer-Reviewed Literature Card (15 Papers)

    private func scientificReferencesCard() -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation(.easeInOut(duration: 0.2)) {
                    local.showReferences.toggle()
                }
            } label: {
                HStack {
                    Label("神经内分泌 × 心跳 × 睡眠 × 心态建模文献依据（15 篇同行评审核心参考）", systemImage: "book.closed.fill")
                        .font(.system(size: 12, weight: .semibold, design: .rounded))
                    Spacer()
                    Image(systemName: local.showReferences ? "chevron.up" : "chevron.down")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                }
            }
            .buttonStyle(.plain)

            if local.showReferences {
                VStack(alignment: .leading, spacing: 4) {
                    Text("【HPG 经期、神经调质与昼夜内分泌】").font(.system(size: 10.5, weight: .bold)).foregroundStyle(.primary)
                    Text("• Stricker et al. (2006) Clin Chem Lab Med — 人类月经周期 E2 / P4 / LH / FSH 逐日临床参考曲线")
                    Text("• Sundström-Poromaa & Gingnell (2014) Front Neurosci — 月经周期激素波动对情绪加工与前额叶认知的调节")
                    Text("• Barth et al. (2015) Front Neurosci — 雌二醇对多巴胺/5-HT 与前额叶激活及孕酮对海马/GABA 环路的影响")
                    Text("• Bäckström et al. (2014) Prog Neurobiol — 别孕烯醇酮 (ALLO) 与 GABA-A 受体在黄体晚期撤退中的情绪机制")
                    Text("• Clow et al. (2010) Neurosci Biobehav Rev — 人类晨间皮质醇唤醒反应 (CAR) 与昼夜 HPA 节律")
                    Text("• Mehta & Prasad (2015) Curr Opin Behav Sci — 双激素假说：高睾酮在低皮质醇门控下提升主动性与主见")
                    Text("• Carter (2014) Annu Rev Psychol — 催产素在亲密联结与缓冲 HPA 皮质醇应激中的神经内分泌机制")

                    Text("【自主神经心跳 (HR / HRV) × 心态整合】").font(.system(size: 10.5, weight: .bold)).foregroundStyle(.primary).padding(.top, 3)
                    Text("• Schmalenberger et al. (2019) J Clin Med — 37 项研究荟萃分析：卵泡期到黄体/经前迷走心率变异性 vmHRV 显著下降 (d=-0.39)")
                    Text("• Jasinski et al. (2024) npj Digital Medicine & Goodale et al. (2019) JMIR — 经期静息心率 RHR 黄体期上升 +3.5~4.6 bpm、呼吸率升高与 HRV 反相波动")
                    Text("• Thayer & Lane (2009) Neurosci Biobehav Rev — 神经内脏整合模型：迷走 HRV 直接表征前额叶-杏仁核情绪调节与心态韧性")
                    Text("• Kemp et al. (2012) PLOS ONE — 催产素提升静息迷走 HRV 与社会亲近能力")
                    Text("• Somers et al. (1993) N Engl J Med — NREM 慢波深睡交感神经降至清醒 41%(心率谷值)，REM 梦境阵发飙升至 215%")
                    Text("• Berntson et al. (1994) Psychophysiology & Luft et al. (2009) Int J Psychophysiol — 认知任务负荷触发迷走撤退与心率跃升，任务后心率恢复速率 (HRR) 受迷走张力与应激激素门控")

                    Text("【激素 × 睡眠架构 × 认知熵 × 声音韵律】").font(.system(size: 10.5, weight: .bold)).foregroundStyle(.primary).padding(.top, 3)
                    Text("• Baker & Lee (2018/2022) Sleep Med Clin — 经期睡眠效应：黄体期 P4/ALLO 增强 N2 睡眠纺锤波、略减 REM，经前撤退致睡眠碎片化")
                    Text("• Borbély (2022) J Sleep Res & Cajochen et al. (2003) J Neuroendocrinol — 双过程睡眠 (Process S × C) 与褪黑素散热降核温促入睡机制")
                    Text("• Buckley & Schatzberg (2005) J Clin Endocrinol Metab — HPA 皮质醇/CRH 抑制慢波深睡 (SWS) 并诱发微觉醒失眠")
                    Text("• Goldstein & Walker (2014) Annu Rev Clin Psychol — REM 睡眠“夜间情绪疗愈”：低去甲肾上腺素环境脱敏杏仁核、重置次日心态")
                    Text("• Aston-Jones & Cohen (2005) Annu Rev Neurosci & Bryant & Haselton (2009) Biol Lett — 蓝斑-去甲肾上腺素探索/利用认知熵增益，及排卵期高 E2 声调轻度上扬")
                    Text("• Kaduk et al. (2026) eBioMedicine Vol.124 (106035) — 血糖与情绪关联 68% 经由主观内感受代谢态（饥饿−饱腹）中介，女性耦合更显著且内感受准确度降低情绪波动")
                    Text("• Gibbons et al. (2013) J Clin Endocrinol Metab 98(5):E847 — 高脂/高蛋白餐显著拉升 Active GLP-1/PYY 并持久抑制晚饱腹期饥饿；高碳餐引发更陡血糖/胰岛素峰")
                    Text("• Hantsoo & Epperson (2020) Neurobiology of Stress 12:100213 — 黄体末期 ALLO 快速撤退 × GABA-A 受体 α4/δ 亚基 48h 重塑滞后放大 BNST 预期焦虑与 HPA 敏感度")
                }
                .font(.system(size: 10.3))
                .foregroundStyle(.secondary)
                .padding(.top, 4)
            }
        }
        .padding(12)
        .background(Color.purple.opacity(0.05), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .stroke(Color.purple.opacity(0.16), lineWidth: 0.9)
        )
    }

    // MARK: - Gut-Brain Metabolic Axis & Postprandial Curves (Kaduk 2026; Gibbons 2013; Hantsoo 2020)

    private func gutBrainMetabolicCard(snap: ModulatorSnapshot) -> some View {
        let colorGlucose = Color(red: 0.92, green: 0.50, blue: 0.10)
        let colorGhrelin = Color(red: 0.88, green: 0.28, blue: 0.48)
        let colorGlp1 = Color(red: 0.14, green: 0.68, blue: 0.46)

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text("🍽️ 肠-脑代谢轴与餐后激素对照曲线（Kaduk 2026 × Gibbons 2013）")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                Text("🐚 钱包 \(snap.shell_coins) 贝壳币")
                    .font(.system(size: 11, weight: .bold, design: .monospaced))
                    .foregroundStyle(.orange)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Color.orange.opacity(0.11), in: Capsule())
            }

            HStack(spacing: 8) {
                readoutPill("血糖", String(format: "%.0f mg/dL", snap.blood_glucose_mg_dl), color: colorGlucose)
                readoutPill("Ghrelin 饥饿素", String(format: "%.0f pg/mL", snap.ghrelin_pg_ml), color: colorGhrelin)
                readoutPill("Active GLP-1", String(format: "%.0f ng/L", snap.glp1_ng_l), color: colorGlp1)
                readoutPill("主观饥饿中介", String(format: "%+.0f%%", snap.interoceptive_hunger * 100.0), color: snap.interoceptive_hunger >= 0.35 ? .red : .blue)
                readoutPill("GABA-A 48h失配", String(format: "%.0f%%", snap.gaba_a_receptor_mismatch * 100.0), color: colorP4)
                Spacer()
            }

            // Gibbons et al. (2013) JCEM 0..180 min postprandial curve comparison:
            // Solid = High-Protein/Fat meal (三文鱼碗 -> sustained GLP-1 & smooth glucose);
            // Dashed = High-Carb/Low-Fat meal (白米饭/甜点 -> steeper glucose spike & lower late GLP-1).
            Canvas { ctx, size in
                let padL: CGFloat = 34
                let padR: CGFloat = 14
                let padT: CGFloat = 14
                let padB: CGFloat = 22
                let w = size.width - padL - padR
                let h = size.height - padT - padB

                let xOf: (Double) -> CGFloat = { minVal in
                    padL + CGFloat(minVal / 180.0) * w
                }
                let yOf: (Double) -> CGFloat = { norm in
                    padT + CGFloat(1.0 - min(max(norm, 0.0), 1.0)) * h
                }

                // Early (0..60m) vs Late (60..180m) satiety shaded bands (Gibbons 2013 Fig. 1)
                ctx.fill(
                    Path(CGRect(x: xOf(0), y: padT, width: xOf(60) - xOf(0), height: h)),
                    with: .color(Color.green.opacity(0.055))
                )
                ctx.fill(
                    Path(CGRect(x: xOf(60), y: padT, width: xOf(180) - xOf(60), height: h)),
                    with: .color(Color.blue.opacity(0.035))
                )

                for frac in [0.25, 0.50, 0.75] {
                    var g = Path()
                    let y = yOf(frac)
                    g.move(to: CGPoint(x: padL, y: y))
                    g.addLine(to: CGPoint(x: padL + w, y: y))
                    ctx.stroke(g, with: .color(Color.primary.opacity(0.08)), style: StrokeStyle(lineWidth: 0.7, dash: [3, 3]))
                }

                // Time ticks (0, 30, 60, 90, 120, 180 min)
                for m in [0, 30, 60, 90, 120, 180] {
                    let x = xOf(Double(m))
                    ctx.draw(
                        Text("\(m)m").font(.system(size: 9, design: .monospaced)).foregroundStyle(.secondary),
                        at: CGPoint(x: x, y: padT + h + 11)
                    )
                }
                ctx.draw(
                    Text("早饱腹期 0-60m").font(.system(size: 8.8, weight: .semibold)).foregroundStyle(.green.opacity(0.8)),
                    at: CGPoint(x: (xOf(0) + xOf(60)) * 0.5, y: padT + 7)
                )
                ctx.draw(
                    Text("晚饱腹期 60-180m（高蛋白/脂 GLP-1 持久压制饥饿）").font(.system(size: 8.8, weight: .semibold)).foregroundStyle(.blue.opacity(0.8)),
                    at: CGPoint(x: (xOf(60) + xOf(180)) * 0.5, y: padT + 7)
                )

                var glpHflc = Path()
                var glpHcho = Path()
                var glucHflc = Path()
                var glucHcho = Path()
                var ghrelinCurve = Path()

                let steps = 90
                for i in 0...steps {
                    let t = Double(i) * (180.0 / Double(steps))
                    let x = xOf(t)

                    // Active GLP-1 (Gibbons 2013 Fig. 2 middle): HFLC peaks higher & stays elevated 60-180m
                    let glp1Fat = 21.0 + 43.0 * exp(-pow((t - 42.0) / 36.0, 2)) + 24.0 * exp(-pow((t - 115.0) / 72.0, 2))
                    let glp1Carb = 21.0 + 24.0 * exp(-pow((t - 32.0) / 28.0, 2)) + 8.0 * exp(-pow((t - 95.0) / 55.0, 2))

                    // Postprandial Glucose (Gibbons 2013 + Kaduk 2026): HCHO steeper peak + late dip
                    let gFat = 88.0 + 22.0 * exp(-pow((t - 45.0) / 42.0, 2)) + 6.0 * exp(-pow((t - 115.0) / 65.0, 2))
                    let gCarb = 88.0 + 46.0 * exp(-pow((t - 34.0) / 26.0, 2)) - 8.5 * exp(-pow((t - 142.0) / 38.0, 2))

                    // Total Ghrelin suppression nadir ~60-90m then rebound toward fasting 550 pg/mL
                    let ghr = 550.0 - 285.0 * exp(-pow((t - 68.0) / 62.0, 2))

                    let pGlpFat = CGPoint(x: x, y: yOf((glp1Fat - 15.0) / 65.0))
                    let pGlpCarb = CGPoint(x: x, y: yOf((glp1Carb - 15.0) / 65.0))
                    let pGFat = CGPoint(x: x, y: yOf((gFat - 68.0) / 80.0))
                    let pGCarb = CGPoint(x: x, y: yOf((gCarb - 68.0) / 80.0))
                    let pGhr = CGPoint(x: x, y: yOf((ghr - 190.0) / 490.0))

                    if i == 0 {
                        glpHflc.move(to: pGlpFat)
                        glpHcho.move(to: pGlpCarb)
                        glucHflc.move(to: pGFat)
                        glucHcho.move(to: pGCarb)
                        ghrelinCurve.move(to: pGhr)
                    } else {
                        glpHflc.addLine(to: pGlpFat)
                        glpHcho.addLine(to: pGlpCarb)
                        glucHflc.addLine(to: pGFat)
                        glucHcho.addLine(to: pGCarb)
                        ghrelinCurve.addLine(to: pGhr)
                    }
                }

                ctx.stroke(glpHflc, with: .color(colorGlp1), style: StrokeStyle(lineWidth: 2.2, lineCap: .round))
                ctx.stroke(glpHcho, with: .color(colorGlp1.opacity(0.55)), style: StrokeStyle(lineWidth: 1.5, dash: [4, 3]))
                ctx.stroke(glucHflc, with: .color(colorGlucose), style: StrokeStyle(lineWidth: 2.0, lineCap: .round))
                ctx.stroke(glucHcho, with: .color(colorGlucose.opacity(0.65)), style: StrokeStyle(lineWidth: 1.6, dash: [4, 3]))
                ctx.stroke(ghrelinCurve, with: .color(colorGhrelin.opacity(0.88)), style: StrokeStyle(lineWidth: 1.8, lineCap: .round))
            }
            .frame(height: 150)

            HStack(spacing: 12) {
                Text("实线：高蛋白/脂餐（三文鱼碗 · 稳血糖高 GLP-1）")
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(colorGlp1)
                Text("虚线：高碳低脂餐（白米饭/甜点 · 陡血糖峰）")
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(colorGlucose)
                Text("洋红线：Ghrelin 饥饿素（60-90m 谷底→回升）")
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(colorGhrelin)
                Spacer()
            }

            if !snap.current_craving_reason.isEmpty {
                Text("💭 肠-脑驱动行为：\(snap.current_craving_reason)")
                    .font(.system(size: 11, design: .rounded))
                    .foregroundStyle(snap.hungry_begging_active ? .red : .secondary)
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.025), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Compact UI Atoms

    private func phaseJumpButton(_ title: String, day: Int) -> some View {
        let isNear = abs(client.snapshot.cycle_day - Double(day)) < 0.75
        return Button(title) {
            local.inspectedDay = nil
            client.sendCommand(["action": "set_hormone_day", "day": day])
        }
        .buttonStyle(.plain)
        .font(.system(size: 10.5, weight: isNear ? .bold : .medium, design: .rounded))
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(isNear ? Color.blue.opacity(0.85) : Color.primary.opacity(0.07), in: Capsule())
        .foregroundStyle(isNear ? .white : .primary)
    }

    private func actionChip(_ title: String, active: Bool, color: Color, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(.plain)
            .font(.system(size: 10.2, weight: active ? .bold : .medium, design: .rounded))
            .padding(.horizontal, 8)
            .padding(.vertical, 3.5)
            .background(active ? color.opacity(0.85) : Color.primary.opacity(0.07), in: Capsule())
            .foregroundStyle(active ? .white : .primary)
    }

    private func sleepStageBadge(_ stage: String) -> some View {
        let col: Color
        switch stage {
        case "N3": col = Color(red: 0.24, green: 0.28, blue: 0.82)
        case "REM": col = Color(red: 0.68, green: 0.30, blue: 0.92)
        case "N1", "N2": col = colorFSH
        case "Drowsy": col = .orange
        default: col = .green
        }
        return Text(sleepStageLabel(stage))
            .font(.system(size: 10.5, weight: .bold, design: .rounded))
            .padding(.horizontal, 7)
            .padding(.vertical, 2.5)
            .background(col.opacity(0.15), in: Capsule())
            .foregroundStyle(col)
    }

    private func sleepStageLabel(_ stage: String) -> String {
        switch stage {
        case "Wake": return "清醒 Wake"
        case "Drowsy": return "犯困 Drowsy"
        case "N1": return "浅睡 N1"
        case "N2": return "纺锤 N2"
        case "N3": return "慢波 N3"
        case "REM": return "梦境 REM"
        default: return stage
        }
    }

    private func legendToggle(_ name: String, value: String, color: Color, isOn: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Circle()
                    .fill(isOn ? color : Color.secondary.opacity(0.3))
                    .frame(width: 7.5, height: 7.5)
                VStack(alignment: .leading, spacing: 0) {
                    Text(name)
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(isOn ? .primary : .secondary)
                    Text(value)
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(isOn ? color : .secondary)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(isOn ? color.opacity(0.10) : Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 8))
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .stroke(isOn ? color.opacity(0.35) : Color.clear, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }

    private func readoutPill(_ title: String, _ value: String, color: Color) -> some View {
        HStack(spacing: 5) {
            Circle().fill(color).frame(width: 7, height: 7)
            Text(title)
                .font(.system(size: 10.2, weight: .semibold))
            Text(value)
                .font(.system(size: 10.2, weight: .medium, design: .monospaced))
                .foregroundStyle(color)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 3.5)
        .background(color.opacity(0.09), in: Capsule())
    }

    private func gaugeBar(_ label: String, value: Double, color: Color) -> some View {
        let clamped = min(max(value, 0.0), 1.0)
        return VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(label)
                    .font(.system(size: 10.3, design: .rounded))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer()
                Text(String(format: "%.0f%%", clamped * 100.0))
                    .font(.system(size: 10.3, weight: .bold, design: .monospaced))
                    .foregroundStyle(color)
            }
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.primary.opacity(0.08))
                    Capsule()
                        .fill(color.opacity(0.85))
                        .frame(width: max(4, g.size.width * CGFloat(clamped)))
                }
            }
            .frame(height: 6.5)
        }
    }
}

/// Phase-continuous clock for the dashboard ECG & pulsing heart badge so 1Hz BPM updates never cause visual jumps!
@MainActor
private final class EcgPhaseClock: ObservableObject {
    private var lastTime: TimeInterval = 0
    private var beatCycles: Double = 0
    private var smoothFreqHz: Double = 68.0 / 60.0

    func step(now t: TimeInterval, bpm: Double) -> (cycles: Double, freqHz: Double) {
        let targetHz = max(45.0, min(140.0, bpm)) / 60.0
        let dt: Double
        if lastTime == 0 {
            dt = 1.0 / 60.0
        } else {
            dt = min(0.05, max(0.0, t - lastTime))
        }
        lastTime = t
        smoothFreqHz += (targetHz - smoothFreqHz) * (1.0 - exp(-dt * 3.0))
        beatCycles += dt * smoothFreqHz
        return (beatCycles, smoothFreqHz)
    }
}

/// Animated heart badge in the dashboard header physically beating at DaFeiYu's exact live `heart_rate_bpm`!
private struct PulsingHeartBadge: View {
    let bpm: Double
    let hrv: Double
    let color: Color
    @StateObject private var clock = EcgPhaseClock()

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { tl in
            let t = tl.date.timeIntervalSinceReferenceDate
            let (cycles, _) = clock.step(now: t, bpm: bpm)
            let phase = cycles - floor(cycles)
            let beat = exp(-pow((phase - 0.14) / 0.048, 2.0)) + 0.5 * exp(-pow((phase - 0.29) / 0.06, 2.0))
            let scale = 1.0 + 0.16 * beat

            HStack(spacing: 6) {
                Image(systemName: "heart.fill")
                    .font(.system(size: 16))
                    .foregroundStyle(color)
                    .scaleEffect(scale)
                VStack(alignment: .leading, spacing: 0) {
                    Text(String(format: "%.0f BPM", bpm))
                        .font(.system(size: 13.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(color)
                    Text(String(format: "HRV %.0f ms", hrv))
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(color.opacity(0.10 + 0.07 * beat), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .stroke(color.opacity(0.28), lineWidth: 1)
            )
        }
    }
}

/// Real-time 60Hz Lead-II ECG Oscilloscope driven directly by DaFeiYu's live `heart_rate_bpm` & `hrv_rmssd_ms`!
private struct LiveEcgCanvas: View {
    let bpm: Double
    let hrvMs: Double
    let sleepStage: String
    let stress: Double
    @StateObject private var clock = EcgPhaseClock()

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { tl in
            let now = tl.date.timeIntervalSinceReferenceDate
            let (headCycles, smoothFreqHz) = clock.step(now: now, bpm: bpm)
            Canvas { ctx, size in
                let w = size.width
                let h = size.height

                // Deep telemetry dark glass background
                ctx.fill(
                    Path(CGRect(origin: .zero, size: size)),
                    with: .linearGradient(
                        Gradient(colors: [
                            Color(red: 0.07, green: 0.09, blue: 0.14),
                            Color(red: 0.05, green: 0.07, blue: 0.11)
                        ]),
                        startPoint: .zero,
                        endPoint: CGPoint(x: 0, y: h)
                    )
                )

                // Subtle ECG millimeter grid
                let gridStep: CGFloat = 14
                var gx: CGFloat = 0
                while gx <= w {
                    var p = Path()
                    p.move(to: CGPoint(x: gx, y: 0))
                    p.addLine(to: CGPoint(x: gx, y: h))
                    ctx.stroke(p, with: .color(Color.white.opacity(0.055)), lineWidth: 0.5)
                    gx += gridStep
                }
                var gy: CGFloat = 0
                while gy <= h {
                    var p = Path()
                    p.move(to: CGPoint(x: 0, y: gy))
                    p.addLine(to: CGPoint(x: w, y: gy))
                    ctx.stroke(p, with: .color(Color.white.opacity(0.055)), lineWidth: 0.5)
                    gy += gridStep
                }

                // 3.8-second phase-continuous scrolling sweep window (zero 1Hz jump!)
                let windowSecs = 3.8
                let rsaDepth = min(0.075, (hrvMs / 1000.0) * 0.85)
                let baselineY = h * 0.64
                let ampY = h * 0.44

                let traceColor: Color = sleepStage == "N3"
                    ? Color(red: 0.38, green: 0.72, blue: 1.0)
                    : (stress >= 0.45 ? Color(red: 1.0, green: 0.46, blue: 0.34) : Color(red: 0.98, green: 0.32, blue: 0.50))

                let samples = Int(max(140, w))
                var ecgPath = Path()
                var lastPt = CGPoint(x: w, y: baselineY)

                for i in 0...samples {
                    let frac = Double(i) / Double(samples)
                    let dtBack = (1.0 - frac) * windowSecs
                    let c = headCycles - dtBack * smoothFreqHz
                    let modulatedCycles = c + rsaDepth * sin(c * 1.35)
                    let beatPhase = modulatedCycles - floor(modulatedCycles)
                    let v = EndocrineCurveMath.ecgVoltage(phase: beatPhase)
                    let x = CGFloat(frac) * w
                    let y = baselineY - CGFloat(v) * ampY
                    let pt = CGPoint(x: x, y: y)
                    if i == 0 {
                        ecgPath.move(to: pt)
                    } else {
                        ecgPath.addLine(to: pt)
                    }
                    lastPt = pt
                }

                // Soft bloom glow behind the crisp ECG waveform
                ctx.stroke(ecgPath, with: .color(traceColor.opacity(0.32)), style: StrokeStyle(lineWidth: 5.0, lineCap: .round, lineJoin: .round))
                ctx.stroke(ecgPath, with: .color(traceColor), style: StrokeStyle(lineWidth: 1.85, lineCap: .round, lineJoin: .round))

                // Bright oscilloscope tip dot at right edge
                ctx.fill(Path(ellipseIn: CGRect(x: lastPt.x - 5.5, y: lastPt.y - 5.5, width: 11, height: 11)), with: .color(traceColor.opacity(0.45)))
                ctx.fill(Path(ellipseIn: CGRect(x: lastPt.x - 2.6, y: lastPt.y - 2.6, width: 5.2, height: 5.2)), with: .color(.white))
            }
        }
    }
}
