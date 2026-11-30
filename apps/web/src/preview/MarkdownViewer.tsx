import { Markdown } from '../Markdown';
import { Loading } from './Loading';
import type { ViewerProps } from './types';
import { decodeText, useFile } from './useFile';

export default function MarkdownViewer({ url }: ViewerProps) {
  const { data, progress } = useFile(url);
  if (!data) return <Loading {...progress} />;
  return (
    <div className="doc-scroll">
      <article className="reading">
        <Markdown text={decodeText(data)} toc />
      </article>
    </div>
  );
}
