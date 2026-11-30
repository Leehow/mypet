import SwiftUI

/// Anthropomorphic Sign-Off Confirmation Card (Section 3.1):
/// Pops out at screen corner for destructive limb operations or conservative-mode Ring 1 evolution PRs.
struct SignOffSlipView: View {
    let request: PendingSignOff
    var onDecision: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Image(systemName: "doc.badge.gearshape.fill")
                    .foregroundStyle(riskColor)
                Text(request.title)
                    .font(.system(size: 13, weight: .bold, design: .rounded))
                Spacer()
                Text(request.riskLevel.uppercased())
                    .font(.system(size: 9, weight: .heavy))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(riskColor.opacity(0.2), in: Capsule())
                    .foregroundStyle(riskColor)
            }

            Text(request.summary)
                .font(.system(size: 11.5))
                .foregroundStyle(.primary)

            if let diff = request.diffPreview, !diff.isEmpty {
                ScrollView {
                    Text(diff)
                        .font(.system(size: 10, design: .monospaced))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 85)
                .padding(6)
                .background(Color.black.opacity(0.15), in: RoundedRectangle(cornerRadius: 6))
            }

            HStack {
                Button("驳回") { onDecision(false) }
                    .buttonStyle(.bordered)
                    .tint(.red)
                Spacer()
                Button("签字批准") { onDecision(true) }
                    .buttonStyle(.borderedProminent)
                    .tint(.green)
            }
            .controlSize(.small)
        }
        .padding(12)
        .frame(width: 340)
        .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 14))
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .stroke(riskColor.opacity(0.65), lineWidth: 1.5)
        )
        .shadow(color: .black.opacity(0.32), radius: 12, y: 4)
    }

    private var riskColor: Color {
        switch request.riskLevel.lowercased() {
        case "critical", "high": return .red
        case "medium": return .orange
        default: return .blue
        }
    }
}
