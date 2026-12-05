import { useEffect, useLayoutEffect, useRef, useState } from "react";

export interface TileMenuItem {
  label: string;
  /** Shown, but choosing it does nothing. */
  disabled?: boolean;
  /**
   * A mark beside this item, for a list of choices where one is in use.
   * Absent means the item is an ordinary command and has no mark column.
   */
  checked?: boolean;
  onChoose: () => void;
  /** A menu that opens beside this item. */
  children?: TileMenuItem[];
  /** Called when that menu is opened, so its contents can be filled in. */
  onExpand?: () => void;
}

interface TileMenuProps {
  /** Where the pointer was, in the window. */
  x: number;
  y: number;
  /** What the menu is for, read by someone who cannot see it. */
  label?: string;
  items: TileMenuItem[];
  /**
   * Set when the items cannot be used, with the reason. The items are then
   * shown greyed out and the reason is shown under them.
   */
  unavailable: string | null;
  /** Shown under the items. Does not by itself grey them out. */
  note?: string | null;
  onClose: () => void;
}

/** Kept between the menu and the window's edges. */
const MARGIN = 4;

/**
 * Lightfolder's own right-click menu for a tile. It opens at the pointer,
 * moved as needed to fit in the window, and closes when something is
 * chosen, on Escape, and on a click or a scroll anywhere else.
 */
export default function TileMenu({
  x,
  y,
  items,
  unavailable,
  note = null,
  onClose,
  label = "For this item",
}: TileMenuProps) {
  const menu = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState({ left: x, top: y });
  /** The item the keyboard is on, or -1 before any key. */
  const [active, setActive] = useState(-1);
  /** Which item's submenu is open, if one is. */
  const [submenu, setSubmenu] = useState<number | null>(null);
  const [submenuPlace, setSubmenuPlace] = useState({ left: x, top: y });
  const rows = useRef<(HTMLDivElement | null)[]>([]);

  useLayoutEffect(() => {
    const element = menu.current;
    if (!element) return;
    const { width, height } = element.getBoundingClientRect();
    setPlace({
      left: Math.max(MARGIN, Math.min(x, window.innerWidth - width - MARGIN)),
      top: Math.max(MARGIN, Math.min(y, window.innerHeight - height - MARGIN)),
    });
    element.focus();
  }, [x, y]);

  useEffect(() => {
    function onPress(event: Event) {
      if (!menu.current?.contains(event.target as Node)) onClose();
    }
    // Before the grid sees the press, so that the click that closes the
    // menu still selects what was clicked.
    window.addEventListener("mousedown", onPress, true);
    window.addEventListener("wheel", onClose, true);
    window.addEventListener("resize", onClose);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("mousedown", onPress, true);
      window.removeEventListener("wheel", onClose, true);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);

  function choose(item: TileMenuItem) {
    if (unavailable !== null || item.disabled) return;
    if (item.children && item.children.length > 0) return;
    onClose();
    item.onChoose();
  }

  function openSubmenu(index: number) {
    const item = items[index];
    const row = rows.current[index];
    if (!item?.children || item.children.length === 0 || !row) {
      setSubmenu(null);
      return;
    }
    const area = row.getBoundingClientRect();
    const width = 220;
    const left =
      area.right + width + MARGIN > window.innerWidth && area.left - width > MARGIN
        ? area.left - width
        : area.right;
    setSubmenuPlace({
      left,
      top: Math.max(MARGIN, Math.min(area.top, window.innerHeight - MARGIN)),
    });
    setSubmenu(index);
    item.onExpand?.();
  }

  function onKeyDown(event: React.KeyboardEvent) {
    // The menu's keys are not also the grid's.
    event.stopPropagation();
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      onClose();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((now) => (now + 1) % items.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((now) => (now <= 0 ? items.length - 1 : now - 1));
    } else if (event.key === "Home") {
      event.preventDefault();
      setActive(0);
    } else if (event.key === "End") {
      event.preventDefault();
      setActive(items.length - 1);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      if (active >= 0) openSubmenu(active);
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      setSubmenu(null);
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      if (active >= 0) {
        const item = items[active];
        if (item.children && item.children.length > 0) openSubmenu(active);
        else choose(item);
      }
    }
  }

  const childItems = submenu !== null ? items[submenu]?.children : undefined;

  return (
    <div
      ref={menu}
      className="menu"
      role="menu"
      aria-label={label}
      tabIndex={-1}
      style={place}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {items.map((item, index) => (
        <div
          key={item.label}
          ref={(element) => {
            rows.current[index] = element;
          }}
          className={
            index === active || index === submenu ? "menu-item active" : "menu-item"
          }
          role={item.checked === undefined ? "menuitem" : "menuitemradio"}
          aria-checked={item.checked}
          aria-haspopup={item.children ? "menu" : undefined}
          aria-expanded={item.children ? index === submenu : undefined}
          aria-disabled={unavailable !== null || item.disabled === true}
          onMouseEnter={() => {
            setActive(index);
            if (item.children && item.children.length > 0) openSubmenu(index);
            else setSubmenu(null);
          }}
          onClick={() => {
            if (item.children && item.children.length > 0) openSubmenu(index);
            else choose(item);
          }}
        >
          {item.checked !== undefined && (
            <span className="menu-mark" aria-hidden="true">
              {item.checked ? "✓" : ""}
            </span>
          )}
          {item.label}
          {item.children && item.children.length > 0 ? " ›" : ""}
        </div>
      ))}
      {childItems && (
        <div
          className="menu menu-sub"
          role="menu"
          aria-label={items[submenu ?? 0]?.label}
          style={submenuPlace}
          onMouseDown={(event) => event.stopPropagation()}
        >
          {childItems.map((item) => (
            <div
              key={item.label}
              className="menu-item"
              role="menuitem"
              aria-disabled={unavailable !== null || item.disabled === true}
              onClick={() => choose(item)}
            >
              {item.label}
            </div>
          ))}
        </div>
      )}
      {unavailable !== null && <div className="menu-note">{unavailable}</div>}
      {note !== null && <div className="menu-note">{note}</div>}
    </div>
  );
}
