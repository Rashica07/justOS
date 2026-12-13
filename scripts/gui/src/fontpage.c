/* Writes C:\fontpage.html: lines of text in the system's fonts, in a font
 * of its own (@font-face from C:\windows\Fonts, which Chromium loads from
 * memory through DirectWrite, as Steam's interface does with its fonts) and
 * on a canvas, to see which of them Chromium draws. Lines 9 and 10 use a
 * font that never arrives (hang.exe accepts on 127.0.0.1:8765 and never
 * answers), as Steam's interface waits for its own: while a font loads,
 * Chromium draws with its last-resort font. Prints "fontpage-done". */
#include <stdio.h>

int main(void)
{
    FILE *f = fopen("C:\\fontpage.html", "w");
    if (!f) { printf("fontpage: cannot write\n"); return 1; }
    fputs("<!doctype html><html><head><meta charset=utf-8><style>"
          "@font-face{font-family:Own;src:url('file:///C:/windows/Fonts/DejaVuSans.ttf')}"
          "@font-face{font-family:OwnMissing;src:url('file:///C:/windows/Fonts/missing.ttf')}"
          "@font-face{font-family:Hang;src:url('http://127.0.0.1:8765/f.woff2')}"
          "@font-face{font-family:HangSwap;font-display:swap;src:url('http://127.0.0.1:8765/g.woff2')}"
          "body{background:#fff;color:#000;font-size:22px;margin:20px}"
          "</style></head><body>"
          "<div>1 default font: Accedi a Steam</div>"
          "<div style=\"font-family:Arial\">2 Arial: Accedi a Steam</div>"
          "<div style=\"font-family:'Segoe UI'\">3 Segoe UI: Accedi a Steam</div>"
          "<div style=\"font-family:Own\">4 @font-face DejaVu: Accedi a Steam</div>"
          "<div style=\"font-family:OwnMissing,sans-serif\">5 missing @font-face, sans-serif: Accedi</div>"
          "<div style=\"font-family:'Motiva Sans',Arial,Helvetica,sans-serif\">6 Motiva Sans, Arial: Accedi</div>"
          "<div style=\"font-family:Own;font-weight:bold\">7 @font-face bold: Accedi a Steam</div>"
          "<div style=\"font-family:Hang,Arial,sans-serif\">9 font still loading: Accedi a Steam</div>"
          "<div style=\"font-family:HangSwap,Arial,sans-serif\">10 loading, display swap: Accedi</div>"
          "<div style=\"font-family:'DejaVu Sans'\">11 DejaVu Sans: Accedi a Steam</div>"
          "<div style=\"font-family:'Liberation Sans'\">12 Liberation Sans: Accedi a Steam</div>"
          "<div style=\"font-family:'Allo Variable Friendly'\">13 Allo: Accedi a Steam</div>"
          "<canvas id=c width=600 height=40></canvas>"
          "<script>var x=document.getElementById('c').getContext('2d');x.font='22px sans-serif';x.fillText('8 canvas: Accedi a Steam',0,28);"
          "document.fonts.ready.then(function(){document.title='fonts '+document.fonts.size+' '+"
          "Array.from(document.fonts).map(function(f){return f.family+':'+f.status}).join(',')});</script>"
          "</body></html>", f);
    fclose(f);
    printf("fontpage-done\n");
    return 0;
}
