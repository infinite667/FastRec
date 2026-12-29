from PIL import Image,ImageDraw,ImageFont
im=Image.new('RGB',(1400,900),'white');d=ImageDraw.Draw(im);F='C:/Windows/Fonts/'
L=[('segoeui.ttf','FastRec saves the best moments. 1234 Größe übermäßig café'),('segoeui.ttf','Быстрая запись экрана и звука'),('segoeui.ttf','Γρήγορη εγγραφή της οθόνης'),('malgun.ttf','빠른 화면 녹화 프로그램'),('msgothic.ttc','画面を録画するプログラム'),('msyh.ttc','快速录制屏幕和声音'),('LeelawUI.ttf','โปรแกรมบันทึกหน้าจอ'),('Nirmala.ttc','तेज़ स्क्रीन रिकॉर्डिंग'),('segoeui.ttf','تسجيل الشاشة بسرعة')]
y=20
for f,t in L:
    try: font=ImageFont.truetype(F+f,44)
    except OSError as e: print('NOFONT',f); font=ImageFont.truetype(F+'segoeui.ttf',44)
    d.text((40,y),t,font=font,fill='black'); y+=95
im.save('look.png')
