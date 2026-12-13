/* What DirectWrite finds among the system's fonts: Chromium (Electron:
 * Visual Studio Code, Discord; Steam's web helper) asks Skia for the system
 * message font through DirectWrite and, when no typeface comes back,
 * recursed through gfx::win::GetSystemFont until its stack ran out. */
#define COBJMACROS
#include <windows.h>
#include <initguid.h>
#include <dwrite.h>
#include <stdio.h>

static void find(IDWriteFontCollection *c, const WCHAR *name)
{
    UINT32 i = 0;
    BOOL exists = FALSE;
    HRESULT hr = IDWriteFontCollection_FindFamilyName(c, name, &i, &exists);
    printf("dwfonts: find %ls: hr %#lx exists %d index %u\n", name, hr, exists, i);
    if (SUCCEEDED(hr) && exists) {
        IDWriteFontFamily *f;
        IDWriteFont *font;
        if (SUCCEEDED(IDWriteFontCollection_GetFontFamily(c, i, &f))) {
            hr = IDWriteFontFamily_GetFirstMatchingFont(f, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL,
                                                        DWRITE_FONT_STYLE_NORMAL, &font);
            printf("dwfonts:   first matching font hr %#lx\n", hr);
            if (SUCCEEDED(hr)) {
                IDWriteFontFace *face;
                hr = IDWriteFont_CreateFontFace(font, &face);
                printf("dwfonts:   font face hr %#lx\n", hr);
                if (SUCCEEDED(hr)) IDWriteFontFace_Release(face);
                IDWriteFont_Release(font);
            }
            IDWriteFontFamily_Release(f);
        }
    }
}

int main(void)
{
    IDWriteFactory *factory;
    IDWriteFontCollection *c;
    IDWriteGdiInterop *gdi;
    NONCLIENTMETRICSW ncm = {sizeof(ncm)};
    HRESULT hr;
    UINT32 n, i;

    setvbuf(stdout, NULL, _IONBF, 0);
    SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, sizeof(ncm), &ncm, 0);
    printf("dwfonts: message font %ls height %ld\n", ncm.lfMessageFont.lfFaceName, ncm.lfMessageFont.lfHeight);
    hr = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, &IID_IDWriteFactory, (IUnknown **)&factory);
    printf("dwfonts: factory hr %#lx\n", hr);
    if (FAILED(hr)) return 1;
    hr = IDWriteFactory_GetSystemFontCollection(factory, &c, FALSE);
    printf("dwfonts: system collection hr %#lx\n", hr);
    if (FAILED(hr)) return 1;
    n = IDWriteFontCollection_GetFontFamilyCount(c);
    printf("dwfonts: %u families\n", n);
    for (i = 0; i < n && i < 40; i++) {
        IDWriteFontFamily *f;
        IDWriteLocalizedStrings *names;
        WCHAR name[100] = L"?";
        if (SUCCEEDED(IDWriteFontCollection_GetFontFamily(c, i, &f))) {
            if (SUCCEEDED(IDWriteFontFamily_GetFamilyNames(f, &names))) {
                IDWriteLocalizedStrings_GetString(names, 0, name, 100);
                IDWriteLocalizedStrings_Release(names);
            }
            printf("dwfonts: family %u %ls (%u fonts)\n", i, name, IDWriteFontFamily_GetFontCount(f));
            IDWriteFontFamily_Release(f);
        }
    }
    find(c, ncm.lfMessageFont.lfFaceName);
    find(c, L"Segoe UI");
    find(c, L"Tahoma");
    find(c, L"Arial");
    find(c, L"sans");
    if (SUCCEEDED(IDWriteFactory_GetGdiInterop(factory, &gdi))) {
        IDWriteFont *font;
        hr = IDWriteGdiInterop_CreateFontFromLOGFONT(gdi, &ncm.lfMessageFont, &font);
        printf("dwfonts: font from the message LOGFONT hr %#lx\n", hr);
    }
    printf("dwfonts-done\n");
    return 0;
}
