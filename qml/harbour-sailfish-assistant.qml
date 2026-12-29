import QtQuick 2.6
import QtMultimedia 5.4
import Sailfish.Silica 1.0
import "pages"

ApplicationWindow {
    id: app
    allowedOrientations: Orientation.Portrait

    property var messages: []
    property var models: []
    property var extensions: []
    property string modelStatusText: ""
    property string errorText: ""
    property string extensionsNotice: ""
    property bool busy: false
    property bool listening: false
    property bool transcribing: false
    property bool autoSpeak: true
    property bool listenOnOpen: true
    property string sttLang: "auto"
    property bool speaking: false
    property string ttsFile: ""
    property string lastTtsFile: ""

    property Component mainPage: Component { MainPage { } }
    property Component modelsPage: Component { ModelsPage { } }
    property Component extensionsPage: Component { ExtensionsPage { } }
    property Component aboutPage: Component { AboutPage { } }

    MediaPlayer {
        id: ttsPlayer
        onPlaybackStateChanged: app.speaking = (playbackState === MediaPlayer.PlayingState)
        onError: {
            app.speaking = false
            if (typeof bridge !== "undefined")
                bridge.clear_error()
        }
    }

    function refresh() {
        if (typeof bridge === "undefined") return

        var parsedMessages = []
        try { parsedMessages = JSON.parse(bridge.messages) } catch (e) { parsedMessages = [] }
        if (JSON.stringify(parsedMessages) !== JSON.stringify(messages))
            messages = parsedMessages

        var parsedModels = []
        try { parsedModels = JSON.parse(bridge.models_json) } catch (e) { parsedModels = [] }
        if (JSON.stringify(parsedModels) !== JSON.stringify(models))
            models = parsedModels

        var parsedExtensions = []
        try { parsedExtensions = JSON.parse(bridge.extensions_json) } catch (e) { parsedExtensions = [] }
        if (JSON.stringify(parsedExtensions) !== JSON.stringify(extensions))
            extensions = parsedExtensions

        modelStatusText = bridge.model_status
        errorText = bridge.error
        extensionsNotice = bridge.extensions_notice
        busy = bridge.busy
        listening = bridge.listening
        transcribing = bridge.transcribing
        autoSpeak = bridge.auto_speak
        listenOnOpen = bridge.listen_on_open
        sttLang = bridge.stt_lang

        if (bridge.tts_file !== "" && bridge.tts_file !== lastTtsFile) {
            lastTtsFile = bridge.tts_file
            ttsPlayer.stop()
            ttsPlayer.source = "file://" + bridge.tts_file
            ttsPlayer.play()
        }
    }

    function sendText(text) {
        var message = ("" + text).trim()
        if (message.length === 0 || busy || listening || transcribing) return
        errorText = ""
        if (typeof bridge !== "undefined")
            bridge.send_message(message)
        refresh()
    }

    function clearChat() {
        if (typeof bridge === "undefined") return
        bridge.clear_chat()
        refresh()
    }

    function clearError() {
        errorText = ""
        if (typeof bridge !== "undefined") bridge.clear_error()
    }

    function installExtension(source) {
        if (typeof bridge !== "undefined") bridge.install_extension("" + source)
    }

    function deleteExtension(id) {
        if (typeof bridge !== "undefined") bridge.delete_extension("" + id)
    }

    function downloadModel(id) {
        if (typeof bridge === "undefined") return
        bridge.download_model(id)
        refresh()
    }

    function cancelDownload(id) {
        if (typeof bridge === "undefined") return
        bridge.cancel_download(id)
    }

    function selectModel(id) {
        if (typeof bridge === "undefined") return
        bridge.select_model(id)
        refresh()
    }

    function deleteModel(id) {
        if (typeof bridge === "undefined") return
        bridge.delete_model(id)
        refresh()
    }

    function setAutoSpeak(enabled) {
        if (typeof bridge === "undefined") return
        bridge.set_auto_speak(enabled)
        refresh()
    }

    function setListenOnOpen(enabled) {
        if (typeof bridge === "undefined") return
        bridge.set_listen_on_open(enabled)
        refresh()
    }

    function setSttLang(lang) {
        if (typeof bridge === "undefined") return
        bridge.set_stt_lang(lang)
        refresh()
    }

    function startRecording() {
        if (typeof bridge === "undefined") return
        stopSpeech()
        bridge.start_recording()
        refresh()
    }

    function stopRecording() {
        if (typeof bridge === "undefined") return
        bridge.stop_recording()
        refresh()
    }

    function speakMessage(text) {
        if (typeof bridge === "undefined") return
        stopSpeech()
        bridge.speak_text(text)
    }

    function stopSpeech() {
        ttsPlayer.stop()
        speaking = false
        if (typeof bridge !== "undefined")
            bridge.stop_speech()
    }

    Timer {
        interval: 250
        running: true
        repeat: true
        onTriggered: {
            if (typeof bridge !== "undefined") {
                bridge.poll()
                app.refresh()
            }
        }
    }

    initialPage: app.mainPage

    cover: Component {
        CoverBackground {
            Column {
                anchors.centerIn: parent
                spacing: Theme.paddingSmall

                Image {
                    anchors.horizontalCenter: parent.horizontalCenter
                    source: Qt.resolvedUrl("../icon.png")
                    width: Theme.iconSizeMedium
                    height: Theme.iconSizeMedium
                    smooth: true
                    sourceSize.width: Theme.iconSizeMedium * 2
                    sourceSize.height: Theme.iconSizeMedium * 2
                }

                Label {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    elide: Text.ElideRight
                    text: qsTr("Sailfish Assistant")
                    font.pixelSize: Theme.fontSizeExtraSmall
                }
            }

            CoverActionList {
                CoverAction {
                    iconSource: "image://theme/icon-cover-new"
                    onTriggered: {
                        app.activate()
                        app.clearChat()
                    }
                }
            }
        }
    }

    Component.onCompleted: {
        if (typeof bridge !== "undefined") bridge.init()
        app.refresh()
    }
}
