import QtQuick 2.6
import Sailfish.Silica 1.0

Page {
    id: page

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        PullDownMenu {
            MenuItem {
                text: qsTr("Install extension…")
                onClicked: pageStack.push(installDialogComponent)
            }
        }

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
                text: qsTr("All loaded extensions use the same format: declarative English rules plus an optional sandboxed WASM action binary. The shared Rust parser matches rules from every loaded extension; no LLM is used.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: app.extensionsNotice.length > 0
                text: app.extensionsNotice
                color: Theme.highlightColor
                font.pixelSize: Theme.fontSizeSmall
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: app.extensions.length === 0
                text: qsTr("No extensions loaded. Pull down to install from a file or URL.")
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
                        text: qsTr("Runtime: %1 · Actions: %2").arg(modelData.runtime).arg(modelData.actions.length > 0 ? modelData.actions.join(", ") : "none")
                        color: Theme.secondaryColor
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }

                    Button {
                        x: Theme.horizontalPageMargin
                        text: qsTr("Delete extension")
                        onClicked: app.deleteExtension(modelData.id)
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

    Component {
        id: installDialogComponent

        Dialog {
            id: installDialog
            canAccept: sourceField.text.trim().length > 0
            onAccepted: {
                if (sourceField.text.trim().length > 0)
                    app.installExtension(sourceField.text.trim())
                sourceField.text = ""
            }

            Column {
                width: parent.width
                spacing: Theme.paddingLarge

                DialogHeader {
                    title: qsTr("Install extension")
                    acceptText: qsTr("Install")
                    cancelText: qsTr("Cancel")
                }
                Label {
                    x: Theme.horizontalPageMargin
                    width: parent.width - 2 * Theme.horizontalPageMargin
                    wrapMode: Text.Wrap
                    text: qsTr("Enter an extension .zip/.tar.gz URL, a downloaded archive path, or an extracted package directory.")
                    color: Theme.secondaryColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                }
                TextField {
                    id: sourceField
                    x: Theme.horizontalPageMargin
                    width: parent.width - 2 * Theme.horizontalPageMargin
                    label: qsTr("URL or path")
                    placeholderText: "https://…/extension.zip or /home/defaultuser/Downloads/extension.zip"
                }
            }
        }
    }
}
