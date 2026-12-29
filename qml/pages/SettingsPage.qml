import QtQuick 2.6
import Sailfish.Silica 1.0

Page {
    id: page

    property string statusMessage: ""

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        Column {
            id: column
            width: parent.width
            spacing: Theme.paddingMedium

            PageHeader {
                title: qsTr("Model settings")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("Current: %1").arg(app.modelStatusText)
                color: Theme.highlightColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                text: qsTr("Connect to a local OpenAI-compatible server on this phone (loopback only). Leave server fields empty to use the built-in dev commands, or an embedded GGUF model if available.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            TextField {
                id: urlField
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                label: qsTr("Server URL")
                placeholderText: "http://127.0.0.1:8080/v1"
                text: app.modelConfig.server_url || ""
            }

            TextField {
                id: modelField
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                label: qsTr("Model name")
                placeholderText: "local-model"
                text: app.modelConfig.model_name || ""
            }

            TextField {
                id: ggufField
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: app.embeddedSupported
                label: qsTr("Embedded GGUF path")
                placeholderText: "/home/defaultuser/.local/share/sailfish-assistant/models/model.gguf"
                text: app.modelConfig.gguf_path || ""
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: app.embeddedSupported
                wrapMode: Text.Wrap
                text: qsTr("Embedded llama.cpp is built in. If the server fields are empty, the app automatically uses a .gguf file in ~/.local/share/sailfish-assistant/models/ or the path above.")
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Button {
                anchors.horizontalCenter: parent.horizontalCenter
                text: qsTr("Save and reload")
                onClicked: {
                    var result = app.saveModelConfig(urlField.text, modelField.text, ggufField.text)
                    page.statusMessage = result === "ok" ? qsTr("Saved") : ("" + result)
                }
            }

            Button {
                anchors.horizontalCenter: parent.horizontalCenter
                text: qsTr("Use built-in dev model")
                onClicked: {
                    urlField.text = ""
                    modelField.text = ""
                    ggufField.text = ""
                    var result = app.saveModelConfig("", "", "")
                    page.statusMessage = result === "ok" ? qsTr("Using built-in dev model") : ("" + result)
                }
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: page.statusMessage.length > 0
                wrapMode: Text.Wrap
                text: page.statusMessage
                color: Theme.highlightColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }
        }

        VerticalScrollDecorator {}
    }
}
