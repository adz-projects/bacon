import { useEffect, useState } from 'react';
import { imageKind, imageLabel, knownImage, loadImage } from '@/lib/images';

/** A picture in rendered text. Bacon's own show by themselves; one on the web
    is fetched when the user asks (nothing is fetched by opening a note). */
export default function NoteImage({
  src,
  alt,
  forClipboard = false,
}: {
  src: string;
  alt: string;
  /** In HTML handed to another app, a web picture is a plain `<img>`. */
  forClipboard?: boolean;
}) {
  const [url, setUrl] = useState(() => knownImage(src));
  const [failed, setFailed] = useState(false);
  const kind = imageKind(src);

  const load = () => {
    loadImage(src).then(setUrl, () => setFailed(true));
  };
  useEffect(() => {
    if (!url && kind === 'own') load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [src]);

  if (url) {
    return (
      <span className="md-image">
        <img src={url} alt={alt} title={alt || undefined} />
      </span>
    );
  }
  if (forClipboard && kind === 'web') return <img src={src} alt={alt} />;
  if (kind === 'web' && !failed) {
    return (
      <button type="button" className="cm-image-show" onClick={load}>
        {imageLabel(alt, src)}
      </button>
    );
  }
  const label = `Picture${alt.trim() ? `: ${alt.trim()}` : ''}`;
  return (
    <span className="cm-image-missing" data-loading={kind === 'own' && !failed ? '' : undefined}>
      {failed ? `${label} (could not be shown)` : label}
    </span>
  );
}
