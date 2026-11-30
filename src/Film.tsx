import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { itemsPlaying } from "./animations";
import { animationUrl, getAnimation, type AnimationInfo } from "./core";

interface FilmProps {
  id: number;
  /** The item's thumbnail version, so a changed file gets a new film. */
  version: number;
  /** The width and height of the square the picture is fitted in, in pixels. */
  side: number;
}

/**
 * Where a picture of this width and height lies in a square of `side`
 * pixels, fitted inside it and centred, as the thumbnail under it is. In
 * whole pixels.
 */
function fittedInSquare(
  width: number,
  height: number,
  side: number,
): { left: number; top: number; width: number; height: number } {
  const long = Math.max(width, height);
  const across = Math.max(1, Math.round((side * width) / long));
  const down = Math.max(1, Math.round((side * height) / long));
  return {
    left: Math.round((side - across) / 2),
    top: Math.round((side - down) / 2),
    width: across,
    height: down,
  };
}

/**
 * A moving picture (an animated GIF, WebP or PNG) playing over its still
 * thumbnail. The core makes a "film" of it: its pictures, made small, side
 * by side in one JPEG, with how long each is shown. One picture at a time
 * is drawn from the film. Nothing shows until the film has loaded, and
 * nothing at all if there is no film to be had: the still thumbnail
 * underneath is then what the tile shows.
 *
 * The web engine is not given the file itself to play: it would keep every
 * picture of it opened out in memory, hundreds of megabytes for a
 * screenful. A film's size is known beforehand; see `animation.rs`.
 */
export default function Film({ id, version, side }: FilmProps) {
  const [info, setInfo] = useState<AnimationInfo | null>(null);
  const [loaded, setLoaded] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null);
  const film = useRef<HTMLImageElement | null>(null);

  // Lets go of the film as soon as the tile stops playing; see
  // `releaseWhenGone` in the grid. The same function every time: a new
  // one would have React let go of the film each time the tile is drawn.
  const holdFilm = useCallback((image: HTMLImageElement | null) => {
    film.current = image;
    return () => {
      film.current = null;
      image?.removeAttribute("src");
    };
  }, []);

  useEffect(() => {
    let gone = false;
    getAnimation(id, itemsPlaying())
      .then((found) => {
        if (!gone) setInfo(found);
      })
      // The tile keeps its still thumbnail.
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, [id, version]);

  // Draws one picture after another, each for its time, round and round.
  useEffect(() => {
    if (!info || !loaded) return;
    const context = canvas.current?.getContext("2d");
    const source = film.current;
    if (!context || !source) return;
    context.imageSmoothingQuality = "high";
    let picture = 0;
    let timer: ReturnType<typeof setTimeout>;
    const draw = () => {
      const { width, height } = context.canvas;
      context.drawImage(
        source,
        (picture % info.columns) * info.width,
        Math.floor(picture / info.columns) * info.height,
        info.width,
        info.height,
        0,
        0,
        width,
        height,
      );
      timer = setTimeout(() => {
        picture = (picture + 1) % info.delaysMs.length;
        draw();
      }, info.delaysMs[picture]);
    };
    draw();
    return () => clearTimeout(timer);
  }, [info, loaded, side]);

  if (info === null || info.delaysMs.length === 0) return null;
  const place = fittedInSquare(info.width, info.height, side);
  const sharpness = window.devicePixelRatio || 1;
  return (
    <>
      <canvas
        ref={canvas}
        className={loaded ? "tile-animation playing" : "tile-animation"}
        width={Math.round(place.width * sharpness)}
        height={Math.round(place.height * sharpness)}
        style={place as CSSProperties}
        aria-hidden="true"
      />
      <img
        ref={holdFilm}
        className="tile-film"
        src={animationUrl(id, version)}
        alt=""
        hidden
        draggable={false}
        decoding="async"
        onLoad={() => setLoaded(true)}
      />
    </>
  );
}
