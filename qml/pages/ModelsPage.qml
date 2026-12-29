import QtQuick 2.6
import Sailfish.Silica 1.0

Page {
    id: page

    function modelsFor(kind) {
        var out = []
        for (var i = 0; i < app.models.length; i++) {
            if (app.models[i].kind === kind)
                out.push(app.models[i])
        }
        return out
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        Column {
            id: column
            width: parent.width
            spacing: Theme.paddingMedium

            PageHeader {
                title: qsTr("Models & voice")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("Download models once and they run privately on your phone. Simple Russian/English timer and note commands work even before downloading an assistant model.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Row {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                spacing: Theme.paddingMedium

                Column {
                    width: parent.width - speakSwitch.width - parent.spacing
                    spacing: Theme.paddingSmall / 2

                    Label {
                        width: parent.width
                        text: qsTr("Speak replies aloud")
                        color: Theme.primaryColor
                        font.pixelSize: Theme.fontSizeSmall
                    }

                    Label {
                        width: parent.width
                        wrapMode: Text.Wrap
                        text: qsTr("Automatically play synthesized answers when a voice model is available.")
                        color: Theme.secondaryColor
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }
                }

                Switch {
                    id: speakSwitch
                    anchors.verticalCenter: parent.verticalCenter
                    checked: app.autoSpeak
                    onCheckedChanged: {
                        if (checked !== app.autoSpeak)
                            app.setAutoSpeak(checked)
                    }
                }
            }

            SectionHeader { text: qsTr("Assistant") }

            Repeater {
                model: page.modelsFor("assistant")
                delegate: ModelRow { width: page.width; item: modelData }
            }

            SectionHeader { text: qsTr("Speech recognition") }

            Repeater {
                model: page.modelsFor("stt")
                delegate: ModelRow { width: page.width; item: modelData }
            }

            SectionHeader { text: qsTr("Speech synthesis") }

            Repeater {
                model: page.modelsFor("tts")
                delegate: ModelRow { width: page.width; item: modelData }
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("Models shared by harbour-opencode are reused read-only and never deleted from here. Hold the microphone button in the chat to dictate; tap the speaker icon on an answer to hear it.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }
        }

        VerticalScrollDecorator {}
    }
}
