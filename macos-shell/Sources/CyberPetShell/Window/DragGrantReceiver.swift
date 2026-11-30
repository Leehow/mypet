import Foundation
import UniformTypeIdentifiers

/// Drag-to-Grant Authorization Helper (Section 3.1):
/// Converts desktop files or folders dropped onto the Cyber-Pet into a time-limited,
/// read-only `CapabilityTicket` safe for the Ring 0 Workbench Seatbelt sandbox.
enum DragGrantReceiver {
    static func handleDroppedProviders(
        _ providers: [NSItemProvider],
        completion: @escaping (CapabilityTicket?, [String]) -> Void
    ) {
        let group = DispatchGroup()
        var urls: [String] = []
        let lock = NSLock()

        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                group.enter()
                provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                    defer { group.leave() }
                    var resolvedPath: String?
                    if let data = item as? Data,
                       let url = URL(dataRepresentation: data, relativeTo: nil) {
                        resolvedPath = url.path
                    } else if let url = item as? URL {
                        resolvedPath = url.path
                    } else if let str = item as? String, let url = URL(string: str) {
                        resolvedPath = url.path
                    }
                    if let p = resolvedPath {
                        lock.lock()
                        urls.append(p)
                        lock.unlock()
                    }
                }
            }
        }

        group.notify(queue: .main) {
            guard !urls.isEmpty else {
                completion(nil, [])
                return
            }
            let ticket = CapabilityTicket(
                ticket_id: UUID().uuidString.lowercased(),
                granted_paths: urls,
                read_only: true,
                allow_network: false,
                expires_at_unix: UInt64(Date().timeIntervalSince1970) + 1800
            )
            completion(ticket, urls)
        }
    }
}
