import QtQuick
import QtQuick.Shapes

// Every curve-rendered Shape in the widget. Asynchronous on purpose: with a
// synchronous CurveRenderer, Qt 6.8 drops a second path change that arrives
// before the first one was drawn, so a shape sized by a layout stays at an
// earlier width (the day curve in a freshly opened popup). The asynchronous
// path starts again with the latest path.
Shape {
    asynchronous: true
    preferredRendererType: Shape.CurveRenderer
}
