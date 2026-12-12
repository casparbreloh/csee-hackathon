import AppKit

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments.count >= 2 else {
    FileHandle.standardError.write("usage: scan <out.pdf> <line>...\n".data(using: .utf8)!)
    exit(2)
}
var page = CGRect(x: 0, y: 0, width: 595, height: 842)
let url = URL(fileURLWithPath: arguments[0]) as CFURL
guard let context = CGContext(url, mediaBox: &page, nil) else { exit(1) }
context.beginPDFPage(nil)
NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
var y: CGFloat = 720
for (index, line) in arguments.dropFirst().enumerated() {
    let size: CGFloat = index < 2 ? 56 : 28
    let text = NSAttributedString(
        string: line, attributes: [.font: NSFont.boldSystemFont(ofSize: size)])
    text.draw(at: NSPoint(x: 48, y: y))
    y -= size * 1.5
}
context.endPDFPage()
context.closePDF()
