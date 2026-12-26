// FFGUIToolBridge.swift — Reference Swift 6 Wrapper & Unified Precision Studio Surface Adapter
//
// Drop into a macOS 26 / iOS 26 SwiftUI + UIKit target once `FFGUIToolCore.xcframework`
// (wrapping `crates/core/src/platform_bridge.rs`) is linked.

import Foundation
import SwiftUI

public enum SurfaceRole: String, Codable, Sendable {
    case workspaceCanvas = "workspace_canvas"
    case navigationChrome = "navigation_chrome"
    case contentSurface = "content_surface"
    case modalDialog = "modal_dialog"
    case floatingControl = "floating_control"
    case statusBadge = "status_badge"
}

public struct BridgeHardwareDevice: Codable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let available: Bool
}

public struct BridgeCapabilities: Codable, Sendable {
    public let apiVersion: UInt32
    public let engineVersion: String
    public let platform: String
    public let hardwareDevices: [BridgeHardwareDevice]
    public let hasHardwareEncoder: Bool
    public let supportsVideotoolbox: Bool
    public let supportsLivePreview: Bool
    public let supportsMcpPresence: Bool

    enum CodingKeys: String, CodingKey {
        case apiVersion = "api_version"
        case engineVersion = "engine_version"
        case platform
        case hardwareDevices = "hardware_devices"
        case hasHardwareEncoder = "has_hardware_encoder"
        case supportsVideotoolbox = "supports_videotoolbox"
        case supportsLivePreview = "supports_live_preview"
        case supportsMcpPresence = "supports_mcp_presence"
    }
}

public struct BridgeResponseEnvelope<Payload: Decodable & Sendable>: Decodable, Sendable {
    public let apiVersion: UInt32
    public let ok: Bool
    public let data: Payload?
    public let error: String?

    enum CodingKeys: String, CodingKey {
        case apiVersion = "api_version"
        case ok, data, error
    }
}

public enum BridgeEvent: Decodable, Sendable {
    case jobStarted(jobId: UInt64, totalItems: Int)
    case itemStarted(jobId: UInt64, itemId: UInt64)
    case itemProgress(jobId: UInt64, itemId: UInt64, progress: Double)
    case itemFinished(jobId: UInt64, itemId: UInt64, status: String, output: String?, bytes: UInt64?, message: String?)
    case jobFinished(jobId: UInt64)

    enum CodingKeys: String, CodingKey {
        case event
        case jobId = "job_id"
        case totalItems = "total_items"
        case itemId = "item_id"
        case progress
        case outcome
    }

    struct OutcomePayload: Decodable {
        let status: String
        let output: String?
        let bytes: UInt64?
        let message: String?
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try c.decode(String.self, forKey: .event)
        let jobId = try c.decode(UInt64.self, forKey: .jobId)
        switch kind {
        case "job_started":
            self = .jobStarted(jobId: jobId, totalItems: try c.decode(Int.self, forKey: .totalItems))
        case "item_started":
            self = .itemStarted(jobId: jobId, itemId: try c.decode(UInt64.self, forKey: .itemId))
        case "item_progress":
            self = .itemProgress(
                jobId: jobId,
                itemId: try c.decode(UInt64.self, forKey: .itemId),
                progress: try c.decode(Double.self, forKey: .progress)
            )
        case "item_finished":
            let out = try c.decode(OutcomePayload.self, forKey: .outcome)
            self = .itemFinished(
                jobId: jobId,
                itemId: try c.decode(UInt64.self, forKey: .itemId),
                status: out.status,
                output: out.output,
                bytes: out.bytes,
                message: out.message
            )
        default:
            self = .jobFinished(jobId: jobId)
        }
    }
}

/// Precision Studio surface adapter for Apple platforms.
/// Keeps content panels and dialogs calm and high-contrast to match Windows/Linux, while allowing
/// macOS 26 / iOS 26 shells to opt into native `.glassEffect()` only on navigation chrome and
/// lightweight media HUD overlays.
public struct FFGUISurfaceRoleModifier: ViewModifier {
    let role: SurfaceRole

    public func body(content: Content) -> some View {
        switch role {
        case .workspaceCanvas:
            content
        case .navigationChrome:
            // On macOS 26 / iOS 26, navigation chrome may optionally adopt native:
            //   content.glassEffect(.regular, in: .rect(cornerRadius: 10))
            content
                .background(.bar, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        case .contentSurface:
            content
                .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        case .modalDialog:
            content
                .background(.thickMaterial, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        case .floatingControl:
            // On macOS 26 / iOS 26, full-bleed theater controls may adopt native:
            //   content.glassEffect(.regular.interactive(), in: .capsule)
            content
                .background(.ultraThinMaterial, in: Capsule())
        case .statusBadge:
            content
                .background(.clear, in: Capsule())
        }
    }
}

public extension View {
    func ffguiSurfaceRole(_ role: SurfaceRole) -> some View {
        modifier(FFGUISurfaceRoleModifier(role: role))
    }
}
