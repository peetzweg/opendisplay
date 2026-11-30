import { useState } from "react"
import { getMediaUrl, getMp4Video } from "react-tweet"
import type { MediaAnimatedGif, MediaVideo } from "react-tweet/api"

// X's video server answers 403 to any request whose Referer is a site other
// than x.com, and a <video> element can't be told to leave the Referer out.
// So a click swaps the poster for a tiny frame whose document sets
// `referrer: no-referrer` and plays the video from there.
export default function TweetVideo({ media }: { media: MediaVideo | MediaAnimatedGif }) {
  const [playing, setPlaying] = useState(false)
  const { width, height } = media.original_info
  const gif = media.type === "animated_gif"
  return (
    <div className="tweet-video" style={{ aspectRatio: `${width} / ${height}` }}>
      {playing ? (
        <iframe title="Video" srcDoc={frame(getMp4Video(media).url, gif)} allow="autoplay; fullscreen" allowFullScreen />
      ) : (
        <>
          <img src={getMediaUrl(media, "small")} alt="" loading="lazy" decoding="async" />
          <button type="button" aria-label="Play video" onClick={() => setPlaying(true)}>
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12L4 2v20l17-10z" /></svg>
          </button>
        </>
      )}
    </div>
  )
}

function frame(src: string, gif: boolean) {
  const url = src.replace(/&/g, "&amp;").replace(/"/g, "&quot;")
  return `<!doctype html><meta name="referrer" content="no-referrer"><style>html,body{margin:0;height:100%;background:#000;overflow:hidden}video{display:block;width:100%;height:100%;object-fit:contain}</style><video src="${url}" controls autoplay playsinline${gif ? " loop muted" : ""}></video>`
}
