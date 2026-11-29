// ─── Remote images ───────────────────────────────────────────────────────────

const MEDIA_PROXY_HOSTS = [/^([a-z0-9-]+\.)*f95zone\.to$/i];

/**
 * F95's attachment CDN fails Certificate Transparency checks inside WebView2
 * (net::ERR_CERTIFICATE_TRANSPARENCY_REQUIRED), so those images are fetched by
 * Rust over the `libmaly-media` protocol and served from the app's own origin.
 * Every other URL is returned unchanged.
 */
export function mediaUrl(url?: string | null): string | undefined {
  if (!url) return undefined;
  if (!/^https?:\/\//i.test(url)) return url;
  try {
    const { hostname } = new URL(url);
    if (MEDIA_PROXY_HOSTS.some((pattern) => pattern.test(hostname))) {
      return `http://libmaly-media.localhost/i?u=${encodeURIComponent(url)}`;
    }
  } catch {
    /* not a parsable URL — keep it as is */
  }
  return url;
}

// ─── Metadata — Tauri platform adapter ───────────────────────────────────────
// All pure utility functions live in src/core/metadataUtils.ts.
// This module re-exports everything from there and adds the Tauri invoke wrappers.

import { invoke } from "@tauri-apps/api/core";
import type { GameMetadata } from "../types";

export * from "../core/metadataUtils";

// ─── Tauri invoke wrappers ────────────────────────────────────────────────────

export async function invokeMetadataForUrl(url: string) {
  return invoke<GameMetadata>("fetch_metadata_for_url", { url });
}

export async function invokeMetadataBySource(source: string, url: string) {
  return invoke<GameMetadata>("fetch_metadata_by_source", { source, url });
}