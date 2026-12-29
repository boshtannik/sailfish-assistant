import QtQuick 2.6
import Sailfish.Silica 1.0

Page {
    id: page

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        Column {
            id: column
            width: parent.width
            spacing: Theme.paddingMedium

            PageHeader {
                title: qsTr("Extensions")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("Loaded command-rule extensions. Each extension provides declarative English parsing rules and optionally a sandboxed WASM action binary. The shared Rust parser matches all loaded rules; no LLM prompt is used.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: app.extensions.length === 0
                text: qsTr("No extensions loaded.")
                color: Theme.secondaryColor
            }

            Repeater {
                model: app.extensions
                delegate: Column {
                    width: page.width
                    spacing: Theme.paddingSmall

                    Label {
                        x: Theme.horizontalPageMargin
                        width: parent.width - 2 * Theme.horizontalPageMargin
                        wrapMode: Text.Wrap
                        text: modelData.name + " (" + modelData.id + " v" + modelData.version + ")"
                        color: Theme.highlightColor
                        font.pixelSize: Theme.fontSizeMedium
                    }

                    Label {
                        x: Theme.horizontalPageMargin
                        width: parent.width - 2 * Theme.horizontalPageMargin
                        wrapMode: Text.Wrap
                        text: modelData.description
                        color: Theme.primaryColor
                        font.pixelSize: Theme.fontSizeSmall
                    }

                    Label {
                        x: Theme.horizontalPageMargin
                        width: parent.width - 2 * Theme.horizontalPageMargin
                        wrapMode: Text.Wrap
                        visible: modelData.error !== undefined && modelData.error !== ""
                        text: qsTr("Error: %1").arg(modelData.error || "")
                        color: "#ff6666"
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }

                    Label {
                        x: Theme.horizontalPageMargin
                        width: parent.width - 2 * Theme.horizontalPageMargin
                        wrapMode: Text.Wrap
                        text: qsTr("Runtime: %1 · Actions: %2").arg(modelData.runtime).arg(modelData.actions.length > 0 ? modelData.actions.join(", ") : "built-in")
                        color: Theme.secondaryColor
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }

                    Label {
                        x: Theme.horizontalPageMargin
                        width: parent.width - 2 * Theme.horizontalPageMargin
                        text: qsTr("Commands")
                        color: Theme.highlightColor
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }

                    Repeater {
                        model: modelData.commands
                        delegate: Column {
                            x: Theme.horizontalPageMargin
                            width: page.width - 2 * Theme.horizontalPageMargin
                            spacing: 2

                            Label {
                                width: parent.width
                                wrapMode: Text.Wrap
                                text: "• " + modelData.name + " → " + modelData.action
                                color: Theme.primaryColor
                                font.pixelSize: Theme.fontSizeExtraSmall
                            }
                            Label {
                                width: parent.width
                                wrapMode: Text.Wrap
                                visible: modelData.patterns.length > 0
                                text: modelData.patterns.join("  |  ")
                                color: Theme.secondaryColor
                                font.pixelSize: Theme.fontSizeExtraSmall
                            }
                        }
                    }

                    Item { width: 1; height: Theme.paddingSmall }
                }
            }
        }

        VerticalScrollDecorator {}
    }
}
