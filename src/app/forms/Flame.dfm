object FlameFrm: TFlameFrm
  Left = 260
  Top = 160
  BorderStyle = bsDialog
  Caption = 'Experimental Flame Rendering'
  ClientHeight = 442
  ClientWidth = 520
  Color = clBtnFace
  Font.Charset = DEFAULT_CHARSET
  Font.Color = clWindowText
  Font.Height = -11
  Font.Name = 'MS Sans Serif'
  Font.Style = []
  OldCreateOrder = False
  Position = poScreenCenter
  OnShow = FormShow
  PixelsPerInch = 96
  TextHeight = 13
  object IntroLabel: TLabel
    Left = 12
    Top = 10
    Width = 496
    Height = 34
    AutoSize = False
    Caption = 'Experimental luminous-density rendering. Auto uses dIFS Density Flame for dIFS scenes and Orbit Flame for other formulas.'
    WordWrap = True
  end
  object ModeLabel: TLabel
    Left = 12
    Top = 58
    Width = 150
    Height = 13
    Caption = 'Renderer'
  end
  object ModeCmb: TComboBox
    Left = 170
    Top = 54
    Width = 338
    Height = 21
    Style = csDropDownList
    TabOrder = 0
    Items.Strings = (
      'Auto (recommended)'
      'Orbit Flame'
      'dIFS Density Flame')
  end
  object SamplesLabel: TLabel
    Left = 12
    Top = 88
    Width = 150
    Height = 13
    Caption = 'Samples (millions)'
  end
  object SamplesEdit: TEdit
    Left = 170
    Top = 84
    Width = 64
    Height = 21
    TabOrder = 1
    Text = '1.0'
  end
  object FilterLabel: TLabel
    Left = 244
    Top = 88
    Width = 38
    Height = 13
    Caption = 'Filter'
  end
  object FilterEdit: TEdit
    Left = 286
    Top = 84
    Width = 44
    Height = 21
    Hint = 'Gaussian point radius in pixels; smaller is sharper, larger is smoother'
    ParentShowHint = False
    ShowHint = True
    TabOrder = 2
    Text = '1.0'
  end
  object StereoCheck: TCheckBox
    Left = 344
    Top = 86
    Width = 174
    Height = 17
    Hint = 'Render both eyes using the current Stereo tab distances and Cross-eyed setting'
    Caption = 'Stereo (current settings)'
    ParentShowHint = False
    ShowHint = True
    TabOrder = 2
  end
  object SizeLabel: TLabel
    Left = 12
    Top = 118
    Width = 150
    Height = 13
    Caption = 'Image size (per eye)'
  end
  object WidthEdit: TEdit
    Left = 170
    Top = 114
    Width = 64
    Height = 21
    TabOrder = 2
    Text = '640'
  end
  object SizeXLabel: TLabel
    Left = 241
    Top = 118
    Width = 12
    Height = 13
    Caption = 'x'
  end
  object HeightEdit: TEdit
    Left = 260
    Top = 114
    Width = 64
    Height = 21
    TabOrder = 3
    Text = '360'
  end
  object ExposureLabel: TLabel
    Left = 12
    Top = 148
    Width = 150
    Height = 13
    Caption = 'Exposure'
  end
  object ExposureEdit: TEdit
    Left = 170
    Top = 144
    Width = 64
    Height = 21
    TabOrder = 4
    Text = '5.0'
  end
  object SaturationLabel: TLabel
    Left = 260
    Top = 148
    Width = 80
    Height = 13
    Caption = 'Saturation'
  end
  object SaturationEdit: TEdit
    Left = 350
    Top = 144
    Width = 64
    Height = 21
    TabOrder = 5
    Text = '1.0'
  end
  object GlowLabel: TLabel
    Left = 422
    Top = 148
    Width = 36
    Height = 13
    Caption = 'Glow'
  end
  object GlowEdit: TEdit
    Left = 464
    Top = 144
    Width = 44
    Height = 21
    Hint = 'Strength of the emitted-light bloom; 0 disables it'
    ParentShowHint = False
    ShowHint = True
    TabOrder = 6
    Text = '1.0'
  end
  object ShiftLabel: TLabel
    Left = 12
    Top = 178
    Width = 150
    Height = 13
    Caption = 'Palette shift (degrees)'
  end
  object ShiftEdit: TEdit
    Left = 170
    Top = 174
    Width = 64
    Height = 21
    TabOrder = 6
    Text = '0'
  end
  object DepthColorLabel: TLabel
    Left = 260
    Top = 178
    Width = 80
    Height = 13
    Caption = 'Depth colour'
  end
  object DepthColorEdit: TEdit
    Left = 350
    Top = 174
    Width = 64
    Height = 21
    TabOrder = 7
    Text = '0.16'
  end
  object ThicknessLabel: TLabel
    Left = 12
    Top = 208
    Width = 150
    Height = 13
    Caption = 'dIFS thickness'
  end
  object ThicknessEdit: TEdit
    Left = 170
    Top = 204
    Width = 64
    Height = 21
    TabOrder = 8
    Text = '0'
  end
  object ThicknessNote: TLabel
    Left = 244
    Top = 207
    Width = 264
    Height = 30
    AutoSize = False
    Caption = 'Use 0 for automatic, or enter a fraction of the visible height.'
    WordWrap = True
  end
  object PresetNote: TLabel
    Left = 12
    Top = 272
    Width = 496
    Height = 32
    AutoSize = False
    Caption = 'More samples reveal detail and reduce noise. Filter is the point radius in pixels: smaller is sharper, larger is smoother.'
    WordWrap = True
  end
  object OcclusionLabel: TLabel
    Left = 12
    Top = 244
    Width = 150
    Height = 13
    Caption = 'dIFS depth handling'
  end
  object OcclusionCmb: TComboBox
    Left = 170
    Top = 240
    Width = 244
    Height = 21
    Hint = 'Soft depth keeps flame translucency while making the nearest surface readable'
    Style = csDropDownList
    ParentShowHint = False
    ShowHint = True
    TabOrder = 9
    Items.Strings = (
      'Transparent'
      'Soft depth (recommended)'
      'Opaque depth')
  end
  object ProgressBar: TProgressBar
    Left = 12
    Top = 312
    Width = 496
    Height = 17
    Max = 1000
    Smooth = True
    TabOrder = 10
  end
  object StatusLabel: TLabel
    Left = 12
    Top = 335
    Width = 496
    Height = 42
    AutoSize = False
    WordWrap = True
  end
  object PreviewBtn: TButton
    Left = 12
    Top = 400
    Width = 110
    Height = 26
    Caption = 'Render Preview'
    TabOrder = 11
    OnClick = PreviewBtnClick
  end
  object SaveBtn: TButton
    Left = 128
    Top = 400
    Width = 120
    Height = 26
    Caption = 'Render and Save...'
    TabOrder = 12
    OnClick = SaveBtnClick
  end
  object CloseBtn: TButton
    Left = 418
    Top = 400
    Width = 90
    Height = 26
    Caption = '@MB:Close'
    TabOrder = 13
    OnClick = CloseBtnClick
  end
end
