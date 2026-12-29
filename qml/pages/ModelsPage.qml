import QtQuick 2.6
import Sailfish.Silica 1.0

Page {
    id: page

    property var languages: [
        { id: "en", name: "English" }
    ]

    function langIndex(lang) {
        for (var i = 0; i < languages.length; i++) {
            if (languages[i].id === lang)
                return i
        }
        return 0
    }

    function changeLang(index) {
        if (index < 0 || index >= languages.length)
            return
        var lang = languages[index].id
        if (lang !== app.sttLang)
            app.setSttLang(lang)
    }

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
                text: qsTr("English-only PoC. Commands are parsed by built-in Rust rules (Extensions), not an LLM. Download speech models/voices here; they run privately on your phone.")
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

            Row {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                spacing: Theme.paddingMedium

                Column {
                    width: parent.width - listenSwitch.width - parent.spacing
                    spacing: Theme.paddingSmall / 2

                    Label {
                        width: parent.width
                        text: qsTr("Listen when app opens")
                        color: Theme.primaryColor
                        font.pixelSize: Theme.fontSizeSmall
                    }

                    Label {
                        width: parent.width
                        wrapMode: Text.Wrap
                        text: qsTr("Start the microphone automatically when the app opens. Press and release the microphone button in the chat to finish and send.")
                        color: Theme.secondaryColor
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }
                }

                Switch {
                    id: listenSwitch
                    anchors.verticalCenter: parent.verticalCenter
                    checked: app.listenOnOpen
                    onCheckedChanged: {
                        if (checked !== app.listenOnOpen)
                            app.setListenOnOpen(checked)
                    }
                }
            }

            SectionHeader { text: qsTr("Speech recognition") }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("Recognition language is fixed to English for this PoC (avoids auto-detection mistakes).")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            ComboBox {
                id: langCombo
                width: parent.width
                label: qsTr("Recognition language")
                menu: ContextMenu {
                    Repeater {
                        model: page.languages
                        MenuItem { text: modelData.name }
                    }
                }
                onCurrentIndexChanged: page.changeLang(currentIndex)
                Component.onCompleted: currentIndex = page.langIndex(app.sttLang)
            }

            Repeater {
                model: page.modelsFor("stt")
                delegate: ModelRow { width: page.width; item: modelData }
            }

            SectionHeader { text: qsTr("Speech synthesis") }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("An English voice is preferred for the PoC; another downloaded voice is used only if no English voice is available.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Repeater {
                model: page.modelsFor("tts")
                delegate: ModelRow { width: page.width; item: modelData }
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("Models shared by harbour-opencode and harbour-translate are reused read-only and never deleted from here. Hold the microphone button in the chat to dictate (or enable Listen when app opens); tap the speaker icon on an answer to hear it, or use the stop button while speaking.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }
        }

        VerticalScrollDecorator {}
    }
}
