import AppKit
let app=NSApplication.shared
func load(_ f:String)->CGImage {NSBitmapImageRep(data:try! Data(contentsOf:URL(fileURLWithPath:f+".png")))!.cgImage!}
// The plate is the pre-reviewed sample desktop, never a screenshot of the current Space.
let bg=load("backdrop")
let pts:[(Int,CGFloat,CGFloat)]=[(0,407,345),(6,611,478),(12,611,478),(16,605,410),(25,361,151),(29,363,151),(34,355,151),(41,378,151),(45,378,151),(51,380,151),(60,498,226),(65,498,226)]
for n in 0..<66 {autoreleasepool {
 let out=NSBitmapImageRep(bitmapDataPlanes:nil,pixelsWide:720,pixelsHigh:515,bitsPerSample:8,samplesPerPixel:4,hasAlpha:true,isPlanar:false,colorSpaceName:.deviceRGB,bytesPerRow:0,bitsPerPixel:0)!
 NSGraphicsContext.saveGraphicsState()
 NSGraphicsContext.current=NSGraphicsContext(bitmapImageRep:out)!
 let ctx=NSGraphicsContext.current!.cgContext
 ctx.draw(bg,in:CGRect(x:0,y:0,width:720,height:515))
 let num=String(format:"%03d",n)
 if n>=8 {
 let panel=load("raw/"+num)
 precondition(panel.width==388 && panel.height==378, "Review new panel dimensions before publishing")
 ctx.saveGState()
 ctx.setShadow(offset:CGSize(width:0,height:-4),blur:16,color:NSColor.black.withAlphaComponent(0.5).cgColor)
 ctx.draw(panel,in:CGRect(x:312,y:69,width:388,height:378))
 ctx.restoreGState()
 }
 var (a,x,y)=pts[0]
 for (t,u,v) in pts.dropFirst(){
  let f=min(1,max(0,Double(n-a)/Double(t-a)))
  let b=f*f*(3-2*f);x+=(u-x)*b;y+=(v-y)*b;a=t
 }
 let cur=NSCursor.arrow,sz=cur.image.size,hot=cur.hotSpot
 cur.image.draw(in:NSRect(x:x-hot.x,y:515-y-(sz.height-hot.y),width:sz.width,height:sz.height))
 NSGraphicsContext.restoreGraphicsState()
 try! out.representation(using:.png,properties:[:])!.write(to:URL(fileURLWithPath:"frames/tidy-folder"+num+".png"))
}}
