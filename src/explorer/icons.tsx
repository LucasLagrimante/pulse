import {
  Code2,
  Download,
  File,
  FileImage,
  FileText,
  FileVideo,
  Folder,
  Home,
  Image as ImageIcon,
  Monitor,
  Music,
  Video,
} from "lucide-react";

import { CODE_EXTS, HEIC_EXTS, IMAGE_EXTS, TEXT_EXTS, VIDEO_EXTS } from "./model";
import type { ExplorerEntry } from "./types";

// Icones de glifo do Explorador: uma pasta rapida por id e um glifo por tipo de entrada.

export function QuickFolderIcon({ id }: { id: string }) {
  switch (id) {
    case "home":
      return <Home size={15} aria-hidden="true" />;
    case "desktop":
      return <Monitor size={15} aria-hidden="true" />;
    case "downloads":
      return <Download size={15} aria-hidden="true" />;
    case "documents":
      return <FileText size={15} aria-hidden="true" />;
    case "pictures":
      return <ImageIcon size={15} aria-hidden="true" />;
    case "videos":
      return <Video size={15} aria-hidden="true" />;
    case "music":
      return <Music size={15} aria-hidden="true" />;
    default:
      return <Folder size={15} aria-hidden="true" />;
  }
}

export function EntryGlyph({ entry, size = 17 }: { entry: ExplorerEntry; size?: number }) {
  if (entry.isDir) {
    return <Folder size={size} className="fe-glyph-dir" aria-hidden="true" />;
  }
  const ext = entry.extension?.toLowerCase() ?? "";
  if (VIDEO_EXTS.has(ext)) {
    return <FileVideo size={size} className="fe-glyph-image" aria-hidden="true" />;
  }
  if (IMAGE_EXTS.has(ext) || HEIC_EXTS.has(ext)) {
    return <FileImage size={size} className="fe-glyph-image" aria-hidden="true" />;
  }
  if (CODE_EXTS.has(ext)) {
    return <Code2 size={size} className="fe-glyph-code" aria-hidden="true" />;
  }
  if (TEXT_EXTS.has(ext)) {
    return <FileText size={size} className="fe-glyph-file" aria-hidden="true" />;
  }
  return <File size={size} className="fe-glyph-file" aria-hidden="true" />;
}
