@main
struct SessionBitrateTest {
    static func main() {
        precondition(SessionBitrate("500 initial")?.kbps == 500)
        precondition(SessionBitrate("100000 stable")?.kbps == 100000)
        precondition(SessionBitrate("6400 congestion")?.description == "Meta de vídeo · 6400 kbps · Redução por perdas ou fila persistente")
        precondition(SessionBitrate("7200 stable")?.reason == "Aumento após seis amostras estáveis")
        for value in ["", "8000", "-8000 stable", "499 stable", "100001 initial", "999 unknown",
                      "7200  initial", "6500 stable ", "7200 initial\n", "8000 initial more"] {
            precondition(SessionBitrate(value) == nil)
        }
        print("OK session bitrate, bounds and reasons")
    }
}
