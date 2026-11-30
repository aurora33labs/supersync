export interface PreviewFile {
  item: string;
  version: number;
  id: string;
  name: string;
  size: number;
  media_type: string;
  sha256?: string;
  /** Where to fetch it when it isn't a project file (public links). */
  urls?: { download: string; inline: string; thumbnail?: string };
}

export interface ViewerProps {
  file: PreviewFile;
  /** Download URL (always an attachment), for viewers that parse bytes in the browser. */
  url: string;
  /** In-place URL (`?inline=1`) for images, PDF, audio and video. */
  inline: string;
}
