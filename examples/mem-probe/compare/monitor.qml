// The mem-probe `monitor` scene's window in Qt Quick (qt-quick-monitor.cpp
// is its backend, `monitor`).
import QtQuick
import QtQuick.Layouts
import QtQuick.Shapes

Window {
    width: 1280
    height: 800
    visible: true
    title: "qt-quick monitor"
    color: "#f4f5f7"

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 8

        Row {
            spacing: 24
            Text { text: "mem-probe monitor"; font.pixelSize: 13; font.bold: true; color: "#1d2025" }
            Text { text: monitor.clock; font.pixelSize: 13; color: "#1d2025" }
            Text { text: monitor.load; font.pixelSize: 13; color: "#1d2025" }
            Text { text: monitor.processes; font.pixelSize: 13; color: "#1d2025" }
            Text { text: monitor.inUse; font.pixelSize: 13; color: "#1d2025" }
        }

        GridLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            columns: 4
            rowSpacing: 8
            columnSpacing: 8
            uniformCellWidths: true
            uniformCellHeights: true

            Repeater {
                model: 20
                delegate: Rectangle {
                    id: card
                    required property int index
                    readonly property color colour: monitor.colour(index)
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    color: "#ffffff"
                    border.color: "#dde0e4"
                    radius: 6

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        anchors.topMargin: 6
                        anchors.bottomMargin: 6
                        spacing: 4

                        RowLayout {
                            Layout.fillWidth: true
                            Text {
                                Layout.fillWidth: true
                                text: monitor.title(card.index)
                                font.pixelSize: 12
                                font.weight: Font.DemiBold
                                color: "#1d2025"
                            }
                            Text {
                                text: monitor.reading(card.index, monitor.tick)
                                font.pixelSize: 12
                                font.features: { "tnum": 1 }
                                color: "#1d2025"
                            }
                        }

                        Item {
                            id: plot
                            Layout.fillWidth: true
                            Layout.fillHeight: true

                            // The curve renderer antialiases on the GPU without
                            // a multisampled layer per graph (Qt 6.6+).
                            Shape {
                                anchors.fill: parent
                                preferredRendererType: Shape.CurveRenderer
                                ShapePath {
                                    strokeColor: "#d6d9de"
                                    strokeWidth: 1
                                    fillColor: "transparent"
                                    PathMultiline {
                                        paths: [0.25, 0.5, 0.75].map(f => {
                                            const y = Math.floor(plot.height * f) + 0.5;
                                            return [Qt.point(0, y), Qt.point(plot.width, y)];
                                        })
                                    }
                                }
                                ShapePath {
                                    strokeColor: "transparent"
                                    fillColor: Qt.alpha(card.colour, 0.25)
                                    PathPolyline {
                                        path: card.index % 2 === 0
                                            ? monitor.band(card.index, monitor.tick, plot.width, plot.height)
                                            : []
                                    }
                                }
                                ShapePath {
                                    strokeColor: card.colour
                                    strokeWidth: 1.5
                                    fillColor: "transparent"
                                    joinStyle: ShapePath.RoundJoin
                                    capStyle: card.index % 2 === 0 ? ShapePath.RoundCap : ShapePath.FlatCap
                                    PathPolyline {
                                        path: monitor.line(card.index, monitor.tick, plot.width, plot.height)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
