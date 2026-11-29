.pragma library

/*
 * Geometry, mode-threshold, and container auto-fit helpers for the Plasma
 * Desktop (Planar) representation of SunReactor.
 *
 * Kept pure so every threshold, cell-snap, bottom-edge shift, and collision
 * fallback is deterministic and directly unit-testable without a compositor.
 */

/*! Minimum full-mode footprint in logical px anchored to the scaled gridUnit.
    Width matches FullRepresentation.Layout.minimumWidth (16 gu) so every skin
    stays unclipped; height (10 gu) leaves room for header, tabs, scrollable
    body, and footer before collapsing into the compact tile. */
function fullThresholds(gridUnit) {
    const gu = gridUnit > 0 ? gridUnit : 18;
    return {
        minWidth: Math.round(gu * 16),
        minHeight: Math.round(gu * 10),
    };
}

/*! True when the desktop widget has been shrunk below the minimum size that can
    comfortably host the full interactive UI and should show DesktopCompactTile. */
function isCompactSize(width, height, gridUnit) {
    if (!(width > 0 && height > 0)) {
        return false;
    }
    const t = fullThresholds(gridUnit);
    return width < t.minWidth || height < t.minHeight;
}

function snapUpToCell(px, cellSize) {
    const step = cellSize > 0 ? cellSize : 1;
    return Math.ceil(px / step) * step;
}

function snapDownToCell(px, cellSize) {
    const step = cellSize > 0 ? cellSize : 1;
    return Math.floor(px / step) * step;
}

/*! Layout metrics for PanelView inside DesktopCompactTile at any tiny size. */
function computeCompactViewLayout(width, height, gridUnit) {
    const w = Math.max(1, width);
    const h = Math.max(1, height);
    const gu = gridUnit > 0 ? gridUnit : 18;
    const minSide = Math.min(w, h);
    const inset = Math.max(3, Math.round(minSide * 0.1));
    const availW = Math.max(12, w - 2 * inset);
    const availH = Math.max(12, h - 2 * inset);
    const wide = availW >= availH * 1.35;
    const tall = availH >= availW * 1.35;
    const vertical = tall;
    const square = !wide && !tall && Math.min(availW, availH) < gu * 4.5;

    let thickness;
    if (square) {
        thickness = Math.min(availW, availH);
    } else if (vertical) {
        thickness = Math.min(availW, Math.round(availH * 0.62));
    } else {
        thickness = Math.min(availH, Math.round(availW * 0.52));
    }

    return {
        inset: inset,
        availW: availW,
        availH: availH,
        vertical: vertical,
        square: square,
        thickness: Math.max(12, thickness),
    };
}

/*! Walks `item`'s parent chain to find the enclosing Plasma desktop ItemContainer
    (exposes `layout` with `positionItem`). Returns null outside desktop containment. */
function findDesktopContainer(item) {
    let cur = item ? item.parent : null;
    while (cur) {
        if (cur.layout !== undefined && cur.layout !== null
                && typeof cur.layout.positionItem === "function") {
            return cur;
        }
        cur = cur.parent;
    }
    return null;
}

/*! Computes the target container geometry `{ changed, y, height, preGrowY, preGrowH }`
    when auto-fitting the desktop widget vertically to `wantedContentH`.

    - Snaps target height UP to a multiple of `cellH` so AppletsLayout.positionItem
      never rounds down and clips content into a scrollbar.
    - Shifts `y` up when growing near the bottom edge of `layoutH`, and restores
      `preGrowY` when shrinking back (e.g. Weather -> Brightness).
    - Respects `isRectAvailable(x, y, w, h)` if provided, clamping growth to
      unobstructed space rather than relocating the widget across the desktop. */
function computeAutoFitGeometry(params) {
    const currentX = params.currentX;
    const currentY = params.currentY;
    const currentW = params.currentW;
    const currentH = params.currentH;
    const wantedContentH = params.wantedContentH;
    const padV = Math.max(0, Math.round(params.padV || 0));
    const cellH = params.cellH > 0 ? params.cellH : 1;
    const minH = Math.max(cellH, Math.ceil(params.minContainerH || cellH * 3));
    const layoutH = params.layoutH > 0 ? params.layoutH : 0;
    const maxH = layoutH > 0 ? Math.max(minH, snapDownToCell(layoutH, cellH)) : Number.POSITIVE_INFINITY;
    const preGrowY = params.preGrowY !== undefined ? params.preGrowY : -1;
    const preGrowH = params.preGrowH !== undefined ? params.preGrowH : -1;
    const isRectAvailable = params.isRectAvailable;

    const rawTargetH = Math.max(minH, Math.ceil(wantedContentH) + padV);
    let targetH = Math.min(maxH, snapUpToCell(rawTargetH, cellH));
    let targetY = currentY;
    let nextPreGrowY = preGrowY;
    let nextPreGrowH = preGrowH;

    if (preGrowY >= 0 && targetH <= preGrowH) {
        targetY = preGrowY;
        nextPreGrowY = -1;
        nextPreGrowH = -1;
    }

    if (layoutH > 0 && targetY + targetH > layoutH) {
        const shiftedY = Math.max(0, snapDownToCell(layoutH - targetH, cellH));
        if (shiftedY < currentY && preGrowY < 0) {
            nextPreGrowY = currentY;
            nextPreGrowH = currentH;
        }
        targetY = shiftedY;
    }

    if (typeof isRectAvailable === "function" && !isRectAvailable(currentX, targetY, currentW, targetH)) {
        let resolved = false;
        if (targetH > currentH) {
            for (let candidateH = targetH - cellH; candidateH >= currentH; candidateH -= cellH) {
                let candidateY = currentY;
                if (layoutH > 0 && candidateY + candidateH > layoutH) {
                    candidateY = Math.max(0, snapDownToCell(layoutH - candidateH, cellH));
                }
                if (isRectAvailable(currentX, candidateY, currentW, candidateH)) {
                    targetH = candidateH;
                    targetY = candidateY;
                    resolved = true;
                    break;
                }
            }
        } else if (isRectAvailable(currentX, currentY, currentW, targetH)) {
            targetY = currentY;
            resolved = true;
        }
        if (!resolved) {
            return {
                changed: false,
                y: currentY,
                height: currentH,
                preGrowY: preGrowY,
                preGrowH: preGrowH,
            };
        }
    }

    const changed = Math.abs(targetH - currentH) >= 1 || Math.abs(targetY - currentY) >= 1;
    return {
        changed: changed,
        y: targetY,
        height: targetH,
        preGrowY: nextPreGrowY,
        preGrowH: nextPreGrowH,
    };
}
