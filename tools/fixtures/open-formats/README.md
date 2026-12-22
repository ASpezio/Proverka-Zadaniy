# Файлы для проверки RTF и OpenDocument

Это вымышленные файлы из соседнего набора legacy-office, пересохранённые в LibreOffice Writer, Calc и Impress. Они содержат кириллицу, таблицу в RTF, два листа с формулой C2 и два слайда. Для повторного создания выполните из корня проекта:

```sh
soffice --headless --convert-to rtf --outdir tools/fixtures/open-formats tools/fixtures/legacy-office/assignment.doc
soffice --headless --convert-to ods --outdir tools/fixtures/open-formats tools/fixtures/legacy-office/calculation.xls
soffice --headless --convert-to odp --outdir tools/fixtures/open-formats tools/fixtures/legacy-office/conclusion.ppt
```

Приложение и сквозной тест используют готовые файлы и не требуют LibreOffice.
