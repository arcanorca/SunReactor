.pragma library

/*
 * Window frames of the pixel skins as lists of art-pixel rectangles
 * {x, y, w, h, c} (PixelPanel draws them), each with its padding - where the
 * content may start - and where its title goes. `t` carries the colours.
 */

function push(list, x, y, w, h, c) {
    if (w > 0 && h > 0) {
        list.push({ x: x, y: y, w: w, h: h, c: String(c) });
    }
}

/*! 1 px outline; `cut` pixels are left off each corner (with a diagonal step). */
function ring(list, x, y, w, h, c, cut) {
    const k = cut || 0;
    push(list, x + k, y, w - 2 * k, 1, c);
    push(list, x + k, y + h - 1, w - 2 * k, 1, c);
    push(list, x, y + Math.max(1, k), 1, h - 2 * Math.max(1, k), c);
    push(list, x + w - 1, y + Math.max(1, k), 1, h - 2 * Math.max(1, k), c);
    for (let i = 1; i < k; ++i) {
        push(list, x + i, y + k - i, 1, 1, c);
        push(list, x + w - 1 - i, y + k - i, 1, 1, c);
        push(list, x + i, y + h - 1 - k + i, 1, 1, c);
        push(list, x + w - 1 - i, y + h - 1 - k + i, 1, 1, c);
    }
}

/*! {l, t, r, b} padding and {ty} title top per style kind. */
function metrics(kind) {
    switch (kind) {
    case "mac":
        return { l: 8, t: 23, r: 9, b: 7, ty: 4 };
    case "amiga":
        return { l: 8, t: 15, r: 8, b: 6, ty: 1 };
    case "c64":
        return { l: 8, t: 17, r: 8, b: 8, ty: 1 };
    case "dmg":
        return { l: 7, t: 14, r: 7, b: 6, ty: 1 };
    default:
        return { l: 5, t: 14, r: 5, b: 5, ty: 0 };
    }
}

/*! The rectangles of one W x H panel; titleW is the laid-out title's width. */
function rects(kind, W, H, titleW, t) {
    const out = [];
    switch (kind) {
    case "mac": {
        // Document window: 1 px frame and drop shadow, six title stripes, close box.
        const w = W - 1;
        const h = H - 1;
        push(out, 0, 0, w, h, t.paper);
        ring(out, 0, 0, w, h, t.ink);
        push(out, 2, h, w - 1, 1, t.ink);
        push(out, w, 2, 1, h - 2, t.ink);
        push(out, 1, 18, w - 2, 1, t.ink);
        for (let y = 4; y <= 14; y += 2) {
            push(out, 2, y, w - 4, 1, t.ink);
        }
        push(out, 8, 4, 13, 11, t.paper);
        ring(out, 9, 4, 11, 11, t.ink);
        if (titleW > 0) {
            push(out, Math.floor((w - titleW) / 2) - 7, 2, titleW + 14, 15, t.paper);
        }
        break;
    }
    case "amiga": {
        // Workbench 1.3 window: white frame and title bar; close gadget, the
        // two drag stripes, the two depth gadgets.
        push(out, 0, 0, W, H, t.paper);
        push(out, 0, 0, W, 10, t.ink);
        push(out, 0, 0, 2, H, t.ink);
        push(out, W - 2, 0, 2, H, t.ink);
        push(out, 0, H - 2, W, 2, t.ink);
        push(out, 2, 1, 14, 8, t.paper);
        push(out, 4, 2, 10, 6, t.ink);
        push(out, 6, 3, 6, 4, t.paper);
        push(out, 8, 4, 2, 2, t.shadow);
        const stripe = 22 + titleW + 6;
        push(out, stripe, 2, W - 40 - stripe, 2, t.paper);
        push(out, stripe, 6, W - 40 - stripe, 2, t.paper);
        for (const x of [W - 36, W - 19]) {
            push(out, x, 0, 2, 10, t.paper);
        }
        // Depth to back (light box over dark), depth to front (dark over light).
        push(out, W - 32, 1, 8, 5, t.paper);
        push(out, W - 28, 4, 8, 5, t.shadow);
        push(out, W - 15, 1, 8, 5, t.shadow);
        push(out, W - 11, 4, 8, 5, t.paper);
        break;
    }
    case "c64":
        // A reverse-video heading and a rule to the right edge, on the character grid.
        // No paper: it is the screen itself, and the border stays whole under it.
        if (titleW > 0) {
            push(out, 0, 0, titleW + 16, 10, t.ink);
            push(out, titleW + 24, 4, W - titleW - 24, 2, t.ink);
        }
        break;
    case "dmg":
        // Menu box: a thick line with cut corners and a thin one inside it.
        // The title is a tab standing on the box.
        push(out, 2, 6, W - 4, H - 8, t.paper);
        ring(out, 0, 4, W, H - 4, t.ink, 2);
        ring(out, 1, 5, W - 2, H - 6, t.ink, 1);
        ring(out, 3, 7, W - 6, H - 10, t.mid, 1);
        if (titleW > 0) {
            push(out, 6, 0, titleW + 4, 11, t.paper);
        }
        break;
    default:
        push(out, 0, 0, W, H, t.paper);
        ring(out, 0, 3, W, H - 3, t.frame);
        if (titleW > 0) {
            push(out, 4, 0, titleW + 4, 8, t.paper);
        }
    }
    return out;
}
