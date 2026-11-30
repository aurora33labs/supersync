import { useEffect, useState } from 'react';
import { fetchFile } from '../api';

/** Loads a file's bytes with progress; aborts when the viewer unmounts or the URL changes. */
export function useFile(url: string) {
  const [data, setData] = useState<ArrayBuffer | null>(null);
  const [progress, setProgress] = useState({ done: 0, total: 0 });
  const [error, setError] = useState<Error | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    setData(null);
    setError(null);
    fetchFile(url, (done, total) => setProgress({ done, total }), controller.signal).then(setData, (e) => {
      if (!controller.signal.aborted) setError(e);
    });
    return () => controller.abort();
  }, [url]);
  if (error) throw error;
  return { data, progress };
}

export const decodeText = (data: ArrayBuffer) => new TextDecoder('utf-8').decode(data).replace(/^﻿/, '');
