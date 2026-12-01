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
 * How a film is laid behind the opening that shows one of its pictures, in
 * whole pixels. `place` is the opening. Around each picture in the film
 * its own edge is repeated (see `MARGIN` in the core's `animation.rs`);
 * on screen that margin is a whole number of pixels too, so that every
 * picture lands on the same pixels as the last and nothing shimmers.
 */
function filmBehind(
  info: AnimationInfo,
  place: { width: number; height: number },
): {
  width: number;
  height: number;
  /** Where the film lies, left and top, while this picture shows. */
  at: (picture: number) => { left: number; top: number };
} {
  const margin = (shown: number, real: number) =>
    info.margin === 0
      ? 0
      : Math.max(1, Math.round((info.margin * shown) / real));
  const marginAcross = margin(place.width, info.width);
  const marginDown = margin(place.height, info.height);
  const across = place.width + 2 * marginAcross;
  const down = place.height + 2 * marginDown;
  return {
    width: info.columns * across,
    height: info.rows * down,
    at: (picture) => ({
      left: -((picture % info.columns) * across + marginAcross),
      top: -(Math.floor(picture / info.columns) * down + marginDown),
    }),
  };
}

/**
 * A moving picture (an animated GIF, WebP or PNG) playing over its still
 * thumbnail. The core makes a "film" of it: its pictures, made small, side
 * by side in one JPEG, with how long each is shown. The film lies behind
 * an opening the size of the thumbnail and is slid along, one picture at
 * a time. Nothing shows until the film has loaded, and nothing at all if
 * there is no film to be had: the still thumbnail underneath is then what
 * the tile shows.
 *
 * The web engine is not given the file itself to play: it would keep every
 * picture of it opened out in memory, hundreds of megabytes for a
 * screenful. A film's size is known beforehand; see `animation.rs`.
 *
 * The film is an ordinary picture on the page, like the thumbnails. It is
 * not drawn on a canvas: on a Mac the web engine hands canvases to a
 * helper program of its own, and the page waits for it. On the Mac build
 * machines that helper kept closing and starting again, and each time the
 * whole grid stopped for seconds.
 */
export default function Film({ id, version, side }: FilmProps) {
  const [info, setInfo] = useState<AnimationInfo | null>(null);
  const [loaded, setLoaded] = useState(false);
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

  // Shows one picture after another, each for its time, round and round.
  useEffect(() => {
    const image = film.current;
    if (!info || !loaded || !image) return;
    const behind = filmBehind(
      info,
      fittedInSquare(info.width, info.height, side),
    );
    let picture = 0;
    let timer: ReturnType<typeof setTimeout>;
    const show = () => {
      const { left, top } = behind.at(picture);
      image.style.left = `${left}px`;
      image.style.top = `${top}px`;
      timer = setTimeout(() => {
        picture = (picture + 1) % info.delaysMs.length;
        show();
      }, info.delaysMs[picture]);
    };
    show();
    return () => clearTimeout(timer);
  }, [info, loaded, side]);

  if (info === null || info.delaysMs.length === 0) return null;
  const place = fittedInSquare(info.width, info.height, side);
  const behind = filmBehind(info, place);
  return (
    <div
      className={loaded ? "tile-animation playing" : "tile-animation"}
      style={place as CSSProperties}
      aria-hidden="true"
    >
      <img
        ref={holdFilm}
        className="tile-film"
        src={animationUrl(id, version)}
        alt=""
        style={{
          width: behind.width,
          height: behind.height,
          ...behind.at(0),
        }}
        draggable={false}
        decoding="async"
        onLoad={() => setLoaded(true)}
      />
    </div>
  );
}
