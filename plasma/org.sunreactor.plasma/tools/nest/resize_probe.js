// SunReactor nest: every geometry change of the plasmashell windows, and the
// start and end of KWin's interactive resize, to resize.py over D-Bus.
// Loaded only into the private KWin of a nest session; moves nothing.
function send(what, w) {
    const g = w.frameGeometry;
    callDBus("org.sunreactor.nest.Driver", "/Driver", "org.sunreactor.nest.Driver", "Window",
             JSON.stringify({ what: what, id: String(w.internalId), dock: !!w.dock, desktop: !!w.desktopWindow, cls: String(w.resourceClass), screen: workspace.virtualScreenSize.width,
                              x: g.x, y: g.y, w: g.width, h: g.height }));
}
const seen = {};
function watch(w) {
    if (seen[w.internalId]) {
        return;
    }
    seen[w.internalId] = true;
    send("added", w);
    w.frameGeometryChanged.connect(() => send("geometry", w));
    w.interactiveMoveResizeStarted.connect(() => send("resize-start", w));
    w.interactiveMoveResizeFinished.connect(() => send("resize-end", w));
}
workspace.windowList().forEach(watch);
// windowAdded has missed the panel in some runs: look again twice a second.
const timer = new QTimer();
timer.interval = 500;
timer.timeout.connect(() => workspace.windowList().forEach(watch));
timer.start();
workspace.windowAdded.connect(watch);
workspace.windowRemoved.connect(w => send("removed", w));
