import AppKit
import SwiftUI
import UniformTypeIdentifiers

@MainActor
final class PetAvatarLocalState: ObservableObject {
    @Published var isDropTargeted = false
    /// Timestamp of last click/mood bounce for smooth 60Hz damped-spring impulse (no frame swap!)
    var impulseStartTime: TimeInterval = 0
    var impulseStrength: Double = 0
    var lastDragTranslation: CGSize = .zero

    /// Phase-continuous 60Hz animation integrators (zero phase jumps even when hormones/sleep change at 1Hz!)
    var lastFrameTime: TimeInterval = 0
    var animTime: Double = 0
    var breathAngle: Double = 0
    var smoothedAmp: Double = 1.0
    /// Monotonic idle pose rotation timer (never divides huge Unix timestamps by varying cadences!)
    var lastPoseSwitchTime: TimeInterval = 0
    var idlePoseSlot: Int = 0

    func triggerBounce(strength: Double = 1.0) {
        impulseStartTime = Date().timeIntervalSinceReferenceDate
        impulseStrength = strength
    }

    func currentIdlePoseSlot(now t: TimeInterval, cadenceSecs: Double) -> Int {
        if lastPoseSwitchTime == 0 {
            lastPoseSwitchTime = t
            return idlePoseSlot
        }
        if t - lastPoseSwitchTime >= cadenceSecs {
            lastPoseSwitchTime = t
            idlePoseSlot &+= 1
        }
        return idlePoseSlot
    }

    /// Advances smooth continuous phases by `dt` without ever multiplying huge Unix timestamps by varying frequencies.
    func stepContinuousPhases(now t: TimeInterval, targetTempo: Double, targetBreathHz: Double, targetAmp: Double) -> (animT: Double, breathSin: Double, amp: Double) {
        let dt: Double
        if lastFrameTime == 0 {
            dt = 1.0 / 60.0
        } else {
            dt = min(0.05, max(0.0, t - lastFrameTime))
        }
        lastFrameTime = t
        animTime += dt * targetTempo
        breathAngle = (breathAngle + dt * targetBreathHz * 2.0 * .pi).truncatingRemainder(dividingBy: 2.0 * .pi * 1000.0)
        // Smooth exponential easing of amplitude (~0.8s time constant)
        let alpha = 1.0 - exp(-dt * 2.2)
        smoothedAmp += (targetAmp - smoothedAmp) * alpha
        return (animTime, sin(breathAngle), smoothedAmp)
    }
}

/// True 60Hz GPU-Animated DaFeiYu (大肥鱼) Rig powering all 100 Expressions:
/// - ZERO frame-swap / ZERO cross-fade APNG ghosting! Renders ONE razor-sharp transparent PNG per expression.
/// - Real-time 60Hz compound breathing, volume-preserving squash-and-stretch, damped spring hop on switches,
///   and 11 tailored vector particle profiles (`bounce | sway | float | nod | puff | shiver | sleep | glow | sparkle | heart | idea`).
/// - Gentle alive idle pose shifts every ~32s while awake & idle so DaFeiYu naturally varies her poses on desktop!
struct PetAvatarView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @ObservedObject var audioListener: SystemAudioListener
    @Binding var isExpanded: Bool
    @ObservedObject var localState: PetAvatarLocalState
    var onDragWindowDelta: (CGSize) -> Void
    var contextActions: PetContextActions

    /// Calm, lively poses DaFeiYu naturally cycles through while happily awake & idle
    private static let awakeIdleVariety: [String] = [
        "joy_wave",
        "aff_headtilt",
        "cur_chin_rest",
        "aff_hug_whale",
        "play_headphones",
        "joy_twirl",
        "cur_think_chin",
        "aff_peek",
        "joy_peace",
        "play_cat_ears",
        "sleep_stretch",
        "aff_blush_smile"
    ]

    /// High-E2 / Ovulatory / High-Cognitive-Entropy sparkling exploration poses
    private static let ovulatoryHighEntropyVariety: [String] = [
        "joy_sparkle",
        "joy_twirl",
        "cur_lightbulb",
        "joy_cheer",
        "play_magic_wand",
        "play_headphones",
        "cur_think_chin",
        "joy_dance"
    ]

    /// Mid-Luteal steady P4/ALLO cozy clingy calm poses
    private static let lutealCozyVariety: [String] = [
        "aff_hug_whale",
        "aff_blush_smile",
        "aff_headtilt",
        "sleep_stargaze",
        "cur_chin_rest",
        "aff_peek"
    ]

    /// Menstrual / Late-Luteal P4 withdrawal gentle self-care poses
    private static let menstrualGentleVariety: [String] = [
        "food_cocoa",
        "stress_heatpatch",
        "aff_hug_whale",
        "sleep_blanket",
        "aff_comfort",
        "sleep_pillow"
    ]

    private static let hungryIdleVariety: [String] = [
        "food_empty_bowl",
        "grump_grumble",
        "grump_pout"
    ]

    private static let grumpyIdleVariety: [String] = [
        "grump_pout",
        "grump_huff",
        "grump_grumble",
        "stress_sigh"
    ]

    private static let stressedIdleVariety: [String] = [
        "stress_overtime",
        "stress_sigh",
        "stress_melted",
        "stress_rain"
    ]

    /// Visibly drowsy / heavy-lidded poses (never mixes wide-eyed stargaze into drowsy states!)
    private static let drowsyIdleVariety: [String] = [
        "sleep_yawn",
        "sleep_droopy",
        "sleep_pillow",
        "stress_sigh"
    ]

    /// Visibly exhausted / mentally fatigued low-battery poses (dark under-eyes, melted slump, heavy sigh)
    private static let fatiguedIdleVariety: [String] = [
        "stress_melted",
        "stress_overtime",
        "stress_sigh",
        "sleep_droopy",
        "sleep_yawn"
    ]

    private static let discomfortIdleVariety: [String] = [
        "stress_heatpatch",
        "sleep_blanket",
        "food_cocoa",
        "sleep_pillow",
        "aff_comfort"
    ]

    /// Upbeat rhythm-synced dancing poses when system music is playing!
    private static let musicDanceVariety: [String] = [
        "joy_dance",
        "play_headphones",
        "joy_twirl",
        "joy_sparkle"
    ]

    /// Mellow / sleepy headphone listening poses
    private static let musicChillVariety: [String] = [
        "play_headphones",
        "aff_blush_smile",
        "play_headphones"
    ]

    /// Cozy watching-video-together poses (peeking, chin rest, munching snack)
    private static let watchVideoVariety: [String] = [
        "aff_peek",
        "cur_chin_rest",
        "food_cookie",
        "aff_headtilt"
    ]

    var body: some View {
        let petSize = CGFloat(config.petSize)

        ZStack {
            // Avatar rig drawn by Core Animation layers on the display link (GPU-composited);
            // SwiftUI only re-evaluates this body when published state changes.
            PetRigLayerView(frameProvider: { t in makeRigFrame(time: t, petSize: petSize) })
                .frame(width: petSize, height: petSize)
                .allowsHitTesting(false)

            if localState.isDropTargeted {
                VStack {
                    Text("📂 松手即只读投喂给大肥鱼")
                        .font(.system(size: 10.5, weight: .bold, design: .rounded))
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3)
                        .background(Color.green.opacity(0.90), in: Capsule())
                        .foregroundStyle(.white)
                    Spacer()
                }
                .allowsHitTesting(false)
            }

            // Native AppKit Mouse/Drag/Click/Right-Click/Drop catcher mounted OUTSIDE TimelineView!
            RightClickMenuBridge(actions: contextActions, spriteBank: spriteBank)
                .frame(width: petSize, height: petSize)
        }
        .frame(width: petSize, height: petSize)
        .contentShape(Rectangle())
    }

    /// One display-link frame of the avatar: which sprite, how she moves, and her particles.
    private func makeRigFrame(time t: TimeInterval, petSize: CGFloat) -> PetRigFrame {
        let snap = client.snapshot
        let beat = audioListener.sampleLiveBeat(now: t)
        let expressionId = resolveActiveExpressionId(time: t, beat: beat)
        let isRemDreaming = (snap.lifecycle_phase == "RemDreaming"
            || snap.sleep_stage == "REM"
            || expressionId == "sleep_dream_float")
        let isAsleep = (isRemDreaming
            || snap.lifecycle_phase == "NremConsolidating"
            || snap.sleep_stage == "N1"
            || snap.sleep_stage == "N2"
            || snap.sleep_stage == "N3")
        let isActivelyEating = snap.avatar_pose_hint.hasPrefix("eating:")
        // STRICT AGENCY GATE: ONLY groove/dance when DaFeiYu actually joined Music co-presence!
        let isGroovingToMusic = client.mediaCompanion.mode == "music"
            && beat.isPlaying
            && !isAsleep
            && !isActivelyEating
            && spriteBank.temporaryOverrideId == nil
        let isWatchingVideo = client.mediaCompanion.mode == "video"
            && !isAsleep
            && !isActivelyEating
            && spriteBank.temporaryOverrideId == nil
        let profile = isRemDreaming
            ? "rem_dream"
            : (isActivelyEating
                ? "eating"
                : (isGroovingToMusic
                    ? "music_groove"
                    : (isWatchingVideo ? "watching_video" : spriteBank.motionProfile(for: expressionId))))
        let sprite = spriteBank.sprite(forId: expressionId)
        _ = syncDisplayedExpression(expressionId: expressionId)

        let motion = computeRigMotion(profile: profile, time: t, snap: snap, beat: beat)
        let dropTargeted = localState.isDropTargeted
        return PetRigFrame(
            size: petSize,
            sprite: sprite?.image,
            isRemDreaming: isRemDreaming,
            dreamPulse: 0.5 + 0.5 * sin(localState.breathAngle),
            scaleX: motion.scaleX,
            scaleY: motion.scaleY,
            tiltDegrees: motion.tiltDegrees,
            offsetX: motion.offsetX,
            offsetY: motion.offsetY,
            shadowScale: motion.shadowScale,
            shadowOpacity: motion.shadowOpacity,
            glowColor: dropTargeted ? Color.green.opacity(0.65) : motion.glowColor,
            glowRadius: dropTargeted ? 14 : motion.glowRadius,
            particles: AmbientParticles.frame(profile: profile, time: t, w: petSize, h: petSize, snap: snap, beat: beat)
        )
    }

    private func resolveActiveExpressionId(time t: TimeInterval, beat: LiveAudioBeatSample) -> String {
        // 1. Explicit user preview override (from Settings gallery or Right-Click menu)
        if let forced = spriteBank.temporaryOverrideId, !forced.isEmpty {
            return spriteBank.resolveExpressionId(from: forced, isSurfing: false)
        }

        // 2. STRICT SLEEP & DREAM LOCK: while sleeping (NREM or REM), NEVER allow transient daytime
        //    reaction moods (`sci_star_chart`, `cur_*`) or wide-eyed `sleep_blanket` to stand DaFeiYu up!
        let snap = client.snapshot
        if snap.lifecycle_phase == "RemDreaming" || snap.sleep_stage == "REM" {
            return spriteBank.resolveExpressionId(from: "sleep_dream_float", isSurfing: false)
        }
        if snap.lifecycle_phase == "NremConsolidating"
            || snap.sleep_stage == "N1"
            || snap.sleep_stage == "N2"
            || snap.sleep_stage == "N3"
        {
            // Verified closed-eye sleeping poses only: `sleep_pillow` (N1 light) -> `sleep_curled` (N2/N3 deep)
            let sleepId = (snap.sleep_stage == "N1") ? "sleep_pillow" : "sleep_curled"
            return spriteBank.resolveExpressionId(from: sleepId, isSurfing: false)
        }

        // 2.5. ACTIVE MULTI-STAGE EATING / DRINKING ANIMATION (uninterruptible by tip blush or surfing tablet!):
        //      Meals smoothly choreograph: serving bowl -> rhythmic chomp (`food_rice_chomp`) -> happy full belly (`food_full_belly`)!
        if snap.avatar_pose_hint.hasPrefix("eating:") {
            let itemId = String(snap.avatar_pose_hint.dropFirst("eating:".count))
            let elapsed = max(0.0, t - client.eatingStartRefTime)
            let exprId = resolveEatingExpressionId(itemId: itemId, elapsed: elapsed)
            return spriteBank.resolveExpressionId(from: exprId, isSurfing: false)
        }

        let staminaRatio = snap.stamina_cap > 0 ? (snap.stamina / snap.stamina_cap) : 0.8
        let isDrowsy = snap.sleep_stage == "Drowsy" || snap.sleep_drive >= 0.62 || staminaRatio < 0.25
        let isFatigued = snap.mental_fatigue >= 0.65 || snap.sleep_debt >= 0.45 || snap.mindset_state.contains("疲惫") || snap.mindset_state.contains("用脑过度") || snap.mindset_state.contains("低电量")
        let isDiscomfort = snap.discomfort >= 0.30
        let isHungry = snap.interoceptive_hunger >= 0.36 || snap.hungry_begging_active

        // 3. Live conversational / activity reaction pushed by Rust BrainEngine (all 100 expressions!)
        //    Do NOT let generic idle/tablet hints (`active_happy`, `surfing_idle`) mask real tiredness or drowsiness.
        if let liveMood = client.liveReactionMood, !liveMood.isEmpty {
            let genericMask = (liveMood == "active_happy" || liveMood == "surfing_idle" || liveMood == "idle_daydream" || liveMood == "joy_wave")
            if !(genericMask && (isDrowsy || isFatigued || isDiscomfort)) {
                return spriteBank.resolveExpressionId(from: liveMood, isSurfing: false)
            }
        }
        // 3.5. AUTHORITATIVE MUSIC / VIDEO CO-PRESENCE POSES (ONLY when DaFeiYu decided to join or host invited!)
        if client.mediaCompanion.mode == "music" && beat.isPlaying && client.liveReactionMood == nil {
            let musicSlot = max(0, beat.beatIndex / 16)
            if isDrowsy && snap.sleep_drive >= 0.78 {
                return spriteBank.resolveExpressionId(from: "play_headphones", isSurfing: false)
            }
            if beat.bpm >= 104.0 || beat.bass >= 0.30 {
                let pick = Self.musicDanceVariety[musicSlot % Self.musicDanceVariety.count]
                return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
            } else {
                let pick = Self.musicChillVariety[musicSlot % Self.musicChillVariety.count]
                return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
            }
        }
        if client.mediaCompanion.mode == "video" && client.liveReactionMood == nil {
            let watchSlot = localState.currentIdlePoseSlot(now: t, cadenceSecs: 36.0)
            let pick = Self.watchVideoVariety[watchSlot % Self.watchVideoVariety.count]
            return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
        }
        // 4. Active background headless browser surfing (only while actively browsing right now!)
        if client.surfing.active {
            return spriteBank.resolveExpressionId(from: "cur_browse_tablet", isSurfing: false)
        }

        // 5. Physiological baseline with steady, grounded pose persistence (no jittery switching!)
        let hint = snap.avatar_pose_hint
        let cadenceSecs: Double
        if isDrowsy || isFatigued || isDiscomfort || snap.hormone_phase == "menstrual" || snap.p4_withdrawal_index > 0.35 || snap.sleep_stage == "N3" {
            cadenceSecs = 58.0
        } else if snap.hormone_phase == "luteal" {
            cadenceSecs = 48.0
        } else if snap.hormone_phase == "ovulatory" {
            cadenceSecs = 32.0
        } else {
            cadenceSecs = 42.0
        }
        let slot = localState.currentIdlePoseSlot(now: t, cadenceSecs: cadenceSecs)
        switch hint {
        case "sleeping_nrem":
            let sleepId = (snap.sleep_stage == "N1") ? "sleep_pillow" : "sleep_curled"
            return spriteBank.resolveExpressionId(from: sleepId, isSurfing: false)
        case "dreaming_rem":
            return spriteBank.resolveExpressionId(from: "sleep_dream_float", isSurfing: false)
        case "stressed_overtime":
            return spriteBank.resolveExpressionId(from: Self.stressedIdleVariety[slot % Self.stressedIdleVariety.count], isSurfing: false)
        case "grumpy_tired":
            return spriteBank.resolveExpressionId(from: Self.grumpyIdleVariety[slot % Self.grumpyIdleVariety.count], isSurfing: false)
        case "drowsy_blinking":
            let pool = isFatigued ? Self.fatiguedIdleVariety : Self.drowsyIdleVariety
            return spriteBank.resolveExpressionId(from: pool[slot % pool.count], isSurfing: false)
        case "fatigued_low_battery":
            return spriteBank.resolveExpressionId(from: Self.fatiguedIdleVariety[slot % Self.fatiguedIdleVariety.count], isSurfing: false)
        case "discomfort_cozy":
            return spriteBank.resolveExpressionId(from: Self.discomfortIdleVariety[slot % Self.discomfortIdleVariety.count], isSurfing: false)
        case "hungry_craving":
            return spriteBank.resolveExpressionId(from: Self.hungryIdleVariety[slot % Self.hungryIdleVariety.count], isSurfing: false)
        case "active_happy", "idle_daydream", "idle_curious", "surfing_idle", "":
            // Always honor genuine somatic/physiological states before falling back to tablet/awake idle!
            if snap.cortisol_stress > 0.55 {
                return spriteBank.resolveExpressionId(from: Self.stressedIdleVariety[slot % Self.stressedIdleVariety.count], isSurfing: false)
            }
            if snap.irritability > 0.45 {
                return spriteBank.resolveExpressionId(from: Self.grumpyIdleVariety[slot % Self.grumpyIdleVariety.count], isSurfing: false)
            }
            if isDrowsy {
                let pool = isFatigued ? Self.fatiguedIdleVariety : Self.drowsyIdleVariety
                return spriteBank.resolveExpressionId(from: pool[slot % pool.count], isSurfing: false)
            }
            if isFatigued {
                return spriteBank.resolveExpressionId(from: Self.fatiguedIdleVariety[slot % Self.fatiguedIdleVariety.count], isSurfing: false)
            }
            if isDiscomfort {
                return spriteBank.resolveExpressionId(from: Self.discomfortIdleVariety[slot % Self.discomfortIdleVariety.count], isSurfing: false)
            }
            if isHungry {
                return spriteBank.resolveExpressionId(from: Self.hungryIdleVariety[slot % Self.hungryIdleVariety.count], isSurfing: false)
            }
            if hint == "surfing_idle" {
                return spriteBank.resolveExpressionId(from: "cur_browse_tablet", isSurfing: false)
            }
            if snap.hormone_phase == "menstrual" || snap.p4_withdrawal_index > 0.35 {
                let pick = Self.menstrualGentleVariety[slot % Self.menstrualGentleVariety.count]
                return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
            }
            if snap.hormone_phase == "ovulatory" || (snap.estradiol_pg_ml > 170.0 && snap.cognitive_entropy >= 0.65) {
                let pick = Self.ovulatoryHighEntropyVariety[slot % Self.ovulatoryHighEntropyVariety.count]
                return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
            }
            if snap.hormone_phase == "luteal" && snap.allopregnanolone_nm > 1.8 {
                let pick = Self.lutealCozyVariety[slot % Self.lutealCozyVariety.count]
                return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
            }
            let pick = Self.awakeIdleVariety[slot % Self.awakeIdleVariety.count]
            return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
        default:
            return spriteBank.resolveExpressionId(from: hint, isSurfing: false)
        }
    }

    /// Multi-stage eating/drinking sprite choreography (`0..18s`):
    /// - Meals (`white_rice`, `ramen_egg`, `salmon_bowl`): bowl/fish -> alternating happy chomp (`food_rice_chomp`) -> `food_full_belly`!
    /// - Treats (`strawberry_cake`, `dark_chocolate`): dessert sprite -> `food_full_belly` finale!
    /// - Drinks & care (`hot_cocoa`, `americano_coffee`, `warm_milk`, `heat_patch`): dedicated cozy pose!
    private func resolveEatingExpressionId(itemId: String, elapsed: Double) -> String {
        switch itemId {
        case "white_rice", "rice", "ramen_egg":
            if elapsed < 3.0 {
                return "food_rice_bowl"
            } else if elapsed < 14.0 {
                // Alternate smoothly every 2.2s between holding bowl & big happy chomp!
                let phase = Int((elapsed - 3.0) / 2.2) % 2
                return phase == 0 ? "food_rice_chomp" : "food_rice_bowl"
            } else {
                return "food_full_belly"
            }
        case "salmon_bowl":
            if elapsed < 3.0 {
                return "food_fish_snack"
            } else if elapsed < 14.0 {
                let phase = Int((elapsed - 3.0) / 2.2) % 2
                return phase == 0 ? "food_rice_chomp" : "food_fish_snack"
            } else {
                return "food_full_belly"
            }
        case "strawberry_cake", "cake":
            return elapsed < 14.0 ? "food_cake" : "food_full_belly"
        case "dark_chocolate", "cookie", "snack", "dessert":
            return elapsed < 14.0 ? "food_cookie" : "food_full_belly"
        case "americano_coffee", "coffee", "espresso":
            return "food_coffee"
        case "hot_cocoa", "cocoa":
            return "food_cocoa"
        case "warm_milk", "warm_tea":
            return "food_tea"
        case "heat_patch", "warm_pack":
            return "stress_heatpatch"
        default:
            return elapsed < 14.0 ? "food_rice_chomp" : "food_full_belly"
        }
    }

    private func syncDisplayedExpression(expressionId: String) -> Bool {
        if spriteBank.currentDisplayedExpressionId != expressionId {
            DispatchQueue.main.async {
                spriteBank.currentDisplayedExpressionId = expressionId
                let phase = client.snapshot.lifecycle_phase
                let isAsleep = (phase == "NremConsolidating" || phase == "RemDreaming")
                if !isAsleep {
                    let e = max(0.45, min(1.25, client.snapshot.motion_energy))
                    localState.triggerBounce(strength: 0.72 * e)
                }
            }
        }
        return true
    }

    // MARK: - 60Hz Smooth Hormone- & Sleep-Modulated Procedural Rig Physics (Zero Heartbeat Twitching!)

    private struct RigMotion {
        var scaleX: CGFloat
        var scaleY: CGFloat
        var tiltDegrees: Double
        var offsetX: CGFloat
        var offsetY: CGFloat
        var shadowScale: CGFloat
        var shadowOpacity: Double
        var glowColor: Color
        var glowRadius: CGFloat
    }

    /// Maps live hormones, sleep stage, stamina & cognitive entropy into smooth, eye-friendly tempo & amplitude scalars
    /// (never jumps on 1Hz ticks and never pulses on every heartbeat!).
    private func hormoneAnimationFeel(for snap: ModulatorSnapshot) -> (tempo: Double, amp: Double, breathHz: Double) {
        switch snap.sleep_stage {
        case "N3":
            return (0.58, 0.78, 0.175) // ~10.5 slow deep breaths/min
        case "N1", "N2":
            return (0.68, 0.80, 0.20)  // ~12 gentle sleep breaths/min
        case "REM":
            return (0.82, 0.90, 0.22)  // smooth dream floating
        case "Drowsy":
            return (0.72, 0.72, 0.21)
        default:
            break
        }

        // Awake hormone × stamina × entropy modulation (subtle, graceful, comfortable to watch!)
        let baseTempo: Double
        let baseAmp: Double
        if snap.hormone_phase == "menstrual" || snap.p4_withdrawal_index > 0.35 {
            // Menstrual / premenstrual: soft, slow, low-amplitude cozy sway
            baseTempo = 0.76
            baseAmp = 0.68
        } else if snap.hormone_phase == "luteal" && snap.allopregnanolone_nm > 1.8 {
            // Mid-luteal P4/ALLO calm: gentle unhurried pace
            baseTempo = 0.86
            baseAmp = 0.84
        } else if snap.hormone_phase == "ovulatory" || (snap.estradiol_pg_ml > 170.0 && snap.cognitive_entropy >= 0.65) {
            // Ovulatory / late-follicular high E2 + high entropy: slightly bouncier & more expressive
            baseTempo = 1.08
            baseAmp = 1.10
        } else {
            // Balanced follicular baseline
            baseTempo = 0.96
            baseAmp = 0.96
        }

        let staminaRatio = snap.stamina_cap > 0 ? min(max(snap.stamina / snap.stamina_cap, 0.0), 1.0) : 0.8
        let staminaDrag = staminaRatio < 0.35 ? (0.78 + staminaRatio * 0.62) : 1.0
        let mentalDrag = snap.mental_fatigue >= 0.55 ? max(0.72, 1.0 - (snap.mental_fatigue - 0.55) * 0.58) : 1.0
        let discomfortDrag = snap.discomfort >= 0.25 ? max(0.76, 1.0 - snap.discomfort * 0.35) : 1.0
        let debtDrag = 1.0 - min(0.22, snap.sleep_debt * 0.30)

        let tempo = max(0.56, min(1.12, baseTempo * staminaDrag * mentalDrag * discomfortDrag * debtDrag))
        let amp = max(0.52, min(1.14, baseAmp * staminaDrag * mentalDrag * discomfortDrag * debtDrag))
        let breathHz = max(0.18, min(0.28, 0.22 * tempo)) // ~11..16.5 smooth calm breaths/min
        return (tempo, amp, breathHz)
    }

    private func computeRigMotion(profile: String, time t: TimeInterval, snap: ModulatorSnapshot, beat: LiveAudioBeatSample) -> RigMotion {
        // Damped spring hop from recent click or expression switch
        let dtImpulse = max(0.0, t - localState.impulseStartTime)
        var impulseHop: Double = 0.0
        var impulseSquash: Double = 0.0
        if dtImpulse < 0.85 && localState.impulseStrength > 0.01 {
            let decay = exp(-6.8 * dtImpulse) * localState.impulseStrength
            impulseHop = -abs(sin(dtImpulse * 11.5)) * 10.5 * decay
            impulseSquash = cos(dtImpulse * 19.0) * 0.045 * decay
        }

        let feel = hormoneAnimationFeel(for: snap)
        let phase = localState.stepContinuousPhases(
            now: t,
            targetTempo: feel.tempo,
            targetBreathHz: feel.breathHz,
            targetAmp: feel.amp
        )
        let u = phase.animT
        let respSin = phase.breathSin
        let amp = phase.amp

        var breathY: Double = 0
        var tilt: Double = 0
        var ox: Double = 0
        var oy: Double = 0
        var glow = Color.blue.opacity(0.18)
        var glowR: CGFloat = 6

        switch profile {
        case "music_groove":
            // Real 60Hz beat-locked dance physics driven by live macOS system audio FFT & bass drum onsets!
            let sleepyScale = (snap.sleep_drive >= 0.78) ? 0.55 : 1.0
            let pulse = beat.beatPulse * sleepyScale
            let grooveDir: Double = (beat.beatIndex % 2 == 0) ? 1.0 : -1.0
            let tempoHz = max(0.8, min(3.0, (beat.bpm > 55 ? beat.bpm : 108.0) / 60.0))
            let grooveSway = sin(t * tempoHz * .pi)
            breathY = respSin * 0.016 + pulse * 0.056 + beat.bass * 0.018 * sleepyScale
            tilt = grooveSway * (3.8 * sleepyScale) + grooveDir * pulse * 5.2
            ox = grooveSway * (2.6 * sleepyScale)
            oy = -(pulse * 10.5 + abs(grooveSway) * 2.4 * sleepyScale)
            let discoBlend = min(1.0, beat.bass * 1.4 + pulse * 0.6)
            glow = (beat.bpm >= 106.0
                ? Color(red: 0.42 + 0.50 * discoBlend, green: 0.66 - 0.18 * discoBlend, blue: 1.0)
                : Color.cyan)
                .opacity(0.24 + 0.22 * pulse)
            glowR = CGFloat(9.0 + pulse * 9.0)

        case "watching_video":
            // Cozy video-watching posture: soft lean-in sway + gentle amused hop on dialogue/audio climax!
            let reactPop = min(1.0, beat.energy * 1.1)
            breathY = respSin * 0.020 + reactPop * 0.014
            tilt = sin(u * 0.95) * 2.1 + 1.2
            oy = -(abs(sin(u * 1.1)) * 2.0 + beat.beatPulse * 2.2)
            glow = Color(red: 0.42, green: 0.76, blue: 1.0).opacity(0.22 + 0.12 * reactPop)
            glowR = CGFloat(9.0 + reactPop * 4.0)

        case "eating":
            // Adorable rhythmic munching & sipping animation: joyful chewing squash-stretch + happy head sway + warm golden glow!
            let chomp = sin(u * 4.8)
            breathY = respSin * 0.018 + chomp * 0.032
            tilt = sin(u * 2.4) * 3.8 + cos(u * 4.8) * 1.1
            oy = -abs(sin(u * 2.4)) * 4.8
            glow = Color(red: 1.0, green: 0.72, blue: 0.28).opacity(0.30)
            glowR = 11

        case "bounce":
            breathY = respSin * (0.022 * amp) + sin(u * 1.45) * (0.008 * amp)
            tilt = sin(u * 1.95) * (2.5 * amp)
            oy = -abs(sin(u * 2.15)) * (4.4 * amp)
            glow = Color.cyan.opacity(0.22)
            glowR = 8

        case "heart":
            breathY = respSin * (0.022 * amp)
            tilt = sin(u * 1.45) * (2.5 * amp)
            oy = -abs(sin(u * 1.45)) * (2.5 * amp)
            glow = Color.pink.opacity(0.24)
            glowR = 9

        case "sparkle":
            breathY = respSin * (0.024 * amp)
            tilt = sin(u * 1.85) * (2.2 * amp)
            oy = -abs(sin(u * 1.95)) * (3.8 * amp)
            glow = Color(red: 1.0, green: 0.78, blue: 0.25).opacity(0.26)
            glowR = 10

        case "glow":
            breathY = respSin * (0.018 * amp)
            tilt = sin(u * 1.0) * (1.6 * amp)
            oy = sin(u * 1.6) * (2.2 * amp)
            glow = Color.cyan.opacity(0.30)
            glowR = 11

        case "idea":
            breathY = respSin * (0.020 * amp)
            tilt = sin(u * 1.4) * (2.1 * amp)
            oy = -abs(sin(u * 1.4)) * (2.3 * amp)
            glow = Color(red: 0.98, green: 0.84, blue: 0.34).opacity(0.24)
            glowR = 10

        case "rem_dream":
            // Dedicated closed-eye REM Dreaming Animation: weightless moonlit levitation + serene cradle sway!
            breathY = respSin * 0.024
            tilt = sin(u * 0.72) * 3.2 + sin(u * 0.34) * 1.1
            ox = cos(u * 0.52) * 2.2
            oy = -7.8 + sin(u * 1.12) * 6.2
            glow = Color(red: 0.62, green: 0.50, blue: 1.0).opacity(0.36)
            glowR = 14

        case "float":
            // Smooth dreamy levitation (no sudden twitches)
            breathY = respSin * 0.020
            tilt = sin(u * 1.05) * 2.8
            oy = -4.2 + sin(u * 1.55) * 6.5
            glow = Color.purple.opacity(0.28)
            glowR = 11

        case "sleep":
            // Slow, deep, tranquil sleep breathing
            let deepAmp = snap.sleep_stage == "N3" ? 0.028 : 0.022
            breathY = respSin * deepAmp
            tilt = -1.6 + respSin * 0.7
            oy = snap.sleep_stage == "N3" ? 3.0 : 2.4
            glow = (snap.sleep_stage == "N3" ? Color.indigo : Color.blue).opacity(0.16)
            glowR = snap.sleep_stage == "N3" ? 7 : 5

        case "nod":
            let nodCycle = pow(max(0.0, sin(u * 0.92)), 3.0)
            breathY = respSin * 0.018 - nodCycle * 0.015
            tilt = nodCycle * 4.2 - 1.0
            oy = nodCycle * 2.2

        case "puff":
            breathY = respSin * (0.026 * amp)
            tilt = sin(u * 2.8) * (2.2 * amp)
            ox = sin(u * 5.2) * (1.1 * amp)
            glow = Color.pink.opacity(0.22)
            glowR = 8

        case "shiver":
            // Gentle controlled nervousness/sigh — never high-frequency screen shake!
            breathY = respSin * 0.020
            tilt = sin(u * 6.5) * 0.75
            ox = sin(u * 8.5) * 0.55
            glow = Color.orange.opacity(0.20)
            glowR = 8

        default: // "sway"
            breathY = respSin * (0.020 * amp) + sin(u * 0.95) * (0.006 * amp)
            tilt = sin(u * 1.2) * (2.0 * amp) + sin(u * 0.55) * (0.55 * amp)
            oy = -abs(sin(u * 1.1)) * (1.7 * amp)
            // Soft hormone-tinted ambient aura (static & gentle, never flashing!)
            if snap.hormone_phase == "ovulatory" {
                glow = Color(red: 1.0, green: 0.76, blue: 0.36).opacity(0.22)
                glowR = 9
            } else if snap.hormone_phase == "menstrual" || snap.p4_withdrawal_index > 0.35 {
                glow = Color.pink.opacity(0.18)
                glowR = 8
            } else if snap.hormone_phase == "luteal" && snap.allopregnanolone_nm > 1.8 {
                glow = Color.purple.opacity(0.18)
                glowR = 8
            }
        }

        let totalStretch = breathY + impulseSquash
        let scaleY = CGFloat(1.0 + totalStretch)
        let scaleX = CGFloat(1.0 - totalStretch * 0.56)
        let finalY = CGFloat(oy + impulseHop)
        let liftFactor = max(0.0, Double(-finalY) / 18.0)
        let shadowScale = CGFloat(max(0.68, 1.0 - liftFactor * 0.28))
        let shadowOpacity = max(0.08, 0.24 - liftFactor * 0.12)

        return RigMotion(
            scaleX: scaleX,
            scaleY: scaleY,
            tiltDegrees: tilt,
            offsetX: CGFloat(ox),
            offsetY: finalY,
            shadowScale: shadowScale,
            shadowOpacity: shadowOpacity,
            glowColor: glow,
            glowRadius: glowR
        )
    }
}
