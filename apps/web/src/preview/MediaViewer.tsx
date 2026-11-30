import { t } from '../i18n';
import { useState } from 'react';
import { bytes } from '../format';
import type { ViewerProps } from './types';

export function VideoViewer({ inline, file }: ViewerProps) {
  const [error, setError] = useState(false);
  if (error) throw new Error(t('viewer.videoFailed'));
  return (
    <div className="media-viewer">
      {/* Streams with HTTP ranges straight from the server; nothing is held in memory. */}
      <video src={inline} controls preload="metadata" playsInline onError={() => setError(true)} aria-label={file.name} />
    </div>
  );
}

export function AudioViewer({ inline, file }: ViewerProps) {
  const [error, setError] = useState(false);
  if (error) throw new Error(t('viewer.audioFailed'));
  return (
    <div className="media-viewer">
      <div className="audio-card">
        <div className="audio-art" aria-hidden>
          ♪
        </div>
        <strong>{file.name}</strong>
        <span className="muted small">{bytes(file.size)}</span>
        <audio src={inline} controls preload="metadata" onError={() => setError(true)} />
      </div>
    </div>
  );
}
